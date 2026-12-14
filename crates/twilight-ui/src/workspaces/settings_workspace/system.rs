use super::super::{
    WorkspacePalette, badge_pill, labeled_select_row, labeled_slider_row, labeled_switch_row,
    section_heading, workspace_card, workspace_palette,
};
use super::SettingsPageView;
use super::helpers::SectionColors;
#[path="plugin_precision.rs"] mod precision;
use super::types::*;
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSwitch, SelectOption,
};
use crate::icons::prime_icon;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, Window,
    div, px, rgb,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// All 8 field types supported by plugin `settings-form` (`pluginSettingsForm.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginFieldKind {
    Text,
    Password,
    Url,
    Select,
    Toggle,
    Range,
    Color,
    Button,
}

impl PluginFieldKind {
    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw {
            "text" => Some(Self::Text),
            "password" | "secret" => Some(Self::Password),
            "url" => Some(Self::Url),
            "select" => Some(Self::Select),
            "toggle" => Some(Self::Toggle),
            "range" => Some(Self::Range),
            "color" => Some(Self::Color),
            "button" => Some(Self::Button),
            _ => None,
        }
    }
}

/// Option entry inside a plugin `select` field (label <= 100 chars, value <= 200 chars).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSettingsOption {
    pub label: String,
    pub value: String,
}

/// Normalized plugin settings field enforcing `pluginSettingsForm.ts` boundaries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsField {
    pub key: String,
    pub label: String,
    pub kind: PluginFieldKind,
    pub section: String,
    pub description: String,
    pub placeholder: String,
    pub value: String,
    pub options: Vec<PluginSettingsOption>,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: String,
    pub command: String,
    #[serde(default)] pub required: bool,
}

fn is_valid_field_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn is_valid_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses and validates a raw JSON array (`PluginSettingsField[]`) enforcing:
/// - `MAX_PLUGIN_SETTINGS_FIELDS = 40`
/// - `MAX_PLUGIN_SETTINGS_OPTIONS = 30`
/// - `MAX_PLUGIN_SETTINGS_VALUE_LEN = 4096`
/// - All 8 field types, range `[min, max]` clamping, non-empty select options, hex colors, empty password echo.
pub fn normalize_plugin_settings_form(raw: &serde_json::Value) -> Vec<PluginSettingsField> {
    normalize_plugin_fields(raw, MAX_PLUGIN_SETTINGS_FIELDS, MAX_PLUGIN_SETTINGS_OPTIONS)
}
fn normalize_plugin_fields(raw:&serde_json::Value, max_fields:usize, max_options:usize)->Vec<PluginSettingsField>{
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items.iter().take(max_fields) {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let key = obj
            .get("key")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let label = obj
            .get("label")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let kind_str = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(kind) = PluginFieldKind::from_str_id(kind_str) else {
            continue;
        };
        if !is_valid_field_key(key) || label.is_empty() || label.chars().count() > 120 {
            continue;
        }
        let section = obj
            .get("group").or_else(||obj.get("section"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(60).collect())
            .unwrap_or_else(|| "常规".into());
        let description = obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(320).collect())
            .unwrap_or_default();
        let placeholder = obj
            .get("placeholder")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(120).collect())
            .unwrap_or_default();
        let command = obj
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 160)
            .unwrap_or("")
            .to_string();

        let mut field = PluginSettingsField {
            key: key.to_string(),
            label: label.to_string(),
            kind,
            section,
            description,
            placeholder,
            value: String::new(),
            options: Vec::new(),
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: String::new(),
            command,
            required: obj.get("required").and_then(serde_json::Value::as_bool).unwrap_or(false),
        };

        let raw_val = obj.get("value");
        match kind {
            PluginFieldKind::Button => {
                out.push(field);
            }
            PluginFieldKind::Select => {
                let mut opts = Vec::new();
                if let Some(arr) = obj.get("options").and_then(|v| v.as_array()) {
                    for o in arr.iter().take(max_options) {
                        if let Some(o_obj) = o.as_object() {
                            let ol = o_obj
                                .get("label")
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .unwrap_or("");
                            let ov = o_obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
                            if !ol.is_empty() && ol.chars().count() <= 100 && ov.len() <= 200 {
                                opts.push(PluginSettingsOption {
                                    label: ol.to_string(),
                                    value: ov.to_string(),
                                });
                            }
                        }
                    }
                }
                if opts.is_empty() {
                    continue;
                }
                field.options = opts;
                field.value = raw_val
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(MAX_PLUGIN_SETTINGS_VALUE_LEN).collect())
                    .unwrap_or_default();
                out.push(field);
            }
            PluginFieldKind::Toggle => {
                let checked = match raw_val {
                    Some(serde_json::Value::Bool(b)) => *b,
                    Some(serde_json::Value::String(s)) => s == "true",
                    _ => false,
                };
                field.value = if checked { "true" } else { "false" }.into();
                out.push(field);
            }
            PluginFieldKind::Color => {
                let hex = raw_val
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                field.value = if is_valid_hex_color(hex) {
                    hex.to_ascii_lowercase()
                } else {
                    "#000000".into()
                };
                out.push(field);
            }
            PluginFieldKind::Range => {
                let Some(min) = obj
                    .get("min")
                    .and_then(|v| v.as_f64())
                    .filter(|n| n.is_finite())
                else {
                    continue;
                };
                let Some(max) = obj
                    .get("max")
                    .and_then(|v| v.as_f64())
                    .filter(|n| n.is_finite())
                else {
                    continue;
                };
                if min >= max {
                    continue;
                }
                let step = obj
                    .get("step")
                    .and_then(|v| v.as_f64())
                    .filter(|n| n.is_finite() && *n > 0.0)
                    .unwrap_or(1.0);
                let current = match raw_val {
                    Some(serde_json::Value::Number(n)) => n.as_f64(),
                    Some(serde_json::Value::String(s)) => s.parse::<f64>().ok(),
                    _ => None,
                }
                .filter(|n| n.is_finite())
                .unwrap_or(min)
                .clamp(min, max);
                field.min = min;
                field.max = max;
                field.step = step;
                field.unit = obj
                    .get("unit")
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(8).collect())
                    .unwrap_or_default();
                field.value = current.to_string();
                out.push(field);
            }
            PluginFieldKind::Password => {
                // Passwords never echo persisted secret values into inputs.
                field.value = String::new();
                out.push(field);
            }
            PluginFieldKind::Text | PluginFieldKind::Url => {
                field.value = raw_val
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(MAX_PLUGIN_SETTINGS_VALUE_LEN).collect())
                    .unwrap_or_default();
                out.push(field);
            }
        }
    }
    out
}

/// Registered plugin settings form bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsFormModel {
    pub plugin_id: String,
    pub plugin_name: String,
    pub panel_id: String,
    pub title: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub reload: Option<String>,
    pub fields: Vec<PluginSettingsField>,
    pub open_select_key: Option<String>,
    #[serde(default)] pub submit:Option<String>,
    #[serde(default)] pub reset:Option<String>,
    #[serde(default)] pub live:bool,
    #[serde(default)] pub notice:String,
    #[serde(default)] pub feedback:String,
    #[serde(default)] pub busy:bool,
    #[serde(default)] pub resetting:bool,
}

#[derive(Clone, Default)]
pub struct PluginSettingsFormActions {
    pub on_pick_color:Option<Rc<dyn Fn(String,String,String,&mut Window,&mut App)>>,
    pub on_change_field: Option<Rc<dyn Fn(String, String, String, &mut Window, &mut App)>>,
    pub on_button_action: Option<Rc<dyn Fn(String, String, String, &mut Window, &mut App)>>,
    pub on_toggle_select: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
}

/// GPUI dynamic renderer for validated plugin `settings-form` panels.
#[derive(IntoElement)]
pub struct PluginSettingsFormView {
    tier:u32,
    id: ElementId,
    model: PluginSettingsFormModel,
    actions: PluginSettingsFormActions,
    style: StyleRefinement,
}

impl PluginSettingsFormModel {
    pub fn button_command(&self, field: &PluginSettingsField) -> String {
        if field.command.is_empty() && field.kind == PluginFieldKind::Button {
            self.submit.clone().unwrap_or_default()
        } else { field.command.clone() }
    }
    /// Preserve the source panel's three distinct commands: save values, reset without
    /// arguments, and a one-shot action carrying the current unsaved form values.
    pub fn command_arguments(&self, key: &str, command: &str, values: serde_json::Map<String, serde_json::Value>) -> Option<Vec<serde_json::Value>> {
        match key {
            "$reload" if self.reload.as_deref() == Some(command) => Some(vec![serde_json::json!({"source":"settingsPanel"})]),
            "$submit" if self.submit.as_deref() == Some(command) => Some(vec![values.into()]),
            "$reset" if self.reset.as_deref() == Some(command) => Some(vec![]),
            _ => self.fields.iter().find(|field| field.key == key && self.button_command(field) == command).map(|field| {
                if field.kind == PluginFieldKind::Button && !self.is_wallpaper_picker() {
                    vec![serde_json::json!({"action":key,"values":values})]
                } else { vec![values.into()] }
            }),
        }
    }
    pub fn is_wallpaper_picker(&self)->bool { self.panel_id=="we-appearance" && self.plugin_id=="com.twilightecho.tool.wallpaper-engine" }
    pub fn live_action(&self,key:&str)->Option<(String,String)>{
        if self.is_wallpaper_picker()&&matches!(key,"filter"|"offsetX"|"offsetY"|"offsetZ"|"zoom"){return Some(("layout".into(),"we.appearance.layout".into()))}
        if self.is_wallpaper_picker()&&matches!(key,"miniCover"|"playbackBg"){return Some((key.into(),"we.appearance.coverage".into()))}
        if self.is_wallpaper_picker()&&key.starts_with("wep."){return Some((key.into(),"we.appearance.properties".into()))}
        if self.is_wallpaper_picker()&&key=="wallpaper"{return Some(("filtering".into(),"we.appearance.filtering".into()))}
        if self.live{return self.submit.clone().map(|cmd|("$submit".into(),cmd))} None
    }
    pub fn owner(&self)->String{if self.submit.is_some(){format!("{}:{}",self.plugin_id,self.panel_id)}else{self.plugin_id.clone()}}
    pub fn load_command_form(&mut self,v:&serde_json::Value)->bool{
        let raw=v.get("form").unwrap_or(v);
        if raw["kind"]!="settings-form"{return false}
        let Some(submit)=raw["submitCommand"].as_str().filter(|s|!s.is_empty()&&s.len()<=160)else{return false};
        let fields=if self.is_wallpaper_picker(){normalize_plugin_fields(&raw["fields"],2048,201)}else{normalize_plugin_settings_form(&raw["fields"])};if fields.is_empty(){return false}
        self.fields=fields;self.submit=Some(submit.into());self.reset=raw["resetCommand"].as_str().filter(|s|!s.is_empty()&&s.len()<=160).map(str::to_owned);
        self.live=raw["live"]==true;self.notice=raw["notice"].as_str().unwrap_or("").chars().take(4096).collect();self.feedback=v["message"].as_str().unwrap_or("").chars().take(1024).collect();self.busy=false;true
    }
}
impl PluginSettingsFormView {
    pub fn motion_tier(mut self,tier:u32)->Self{self.tier=tier;self}
    pub fn new(id: impl Into<ElementId>, model: PluginSettingsFormModel) -> Self {
        Self {
            id: id.into(),
            model,
            tier:240,
            actions: PluginSettingsFormActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: PluginSettingsFormActions) -> Self {
        self.actions = actions;
        self
    }
}

impl Styled for PluginSettingsFormView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn plugin_settings_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    pal: &WorkspacePalette,
    window: &Window,
    cx: &App,
    handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    let id = id.into();
    let audit = id.to_string();
    let label = label.into();
    let theme = crate::ActiveThemeState::for_window(window, cx);
    let bg = theme.and_then(|t| t.tokens.color_opt("--te-settings-search-bg")).unwrap_or(pal.hover_bg);
    let fg = theme.and_then(|t| t.tokens.color_opt("--te-settings-text")).unwrap_or(pal.fg);
    let hover = pal.hover_bg;
    let focus = pal.primary;
    let mut semantic = twilight_theme::native_style::Element::new("button", &["soft-button"]);
    semantic.state.disabled = disabled;
    let css = crate::native_style_scope::ControlStyle::new(semantic, window, cx);
    let css_hover = css.clone();
    let css_focus = css.clone();
    let mut button = div().id(id).role(gpui::Role::Button).aria_label(label.clone())
        .flex().flex_shrink_0().items_center().justify_center().h(px(34.)).px(px(14.))
        .rounded_full().bg(bg).text_color(fg).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD)
        .child(label);
    if disabled {
        button = button.opacity(0.5);
    } else {
        button = button.cursor_pointer().focusable().tab_stop(true)
            .focus_visible(move |s| css_focus.focus_visible(s.border_1().border_color(focus)))
            .hover(move |s| css_hover.hover(s.bg(hover))).on_click(handler);
    }
    div().flex().flex_shrink_0().on_children_prepainted(move |bounds, _, cx|crate::audit::record(audit.clone(),bounds,cx)).child(css.apply(button))
}

impl RenderOnce for PluginSettingsFormView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = crate::ActiveLocaleState::current(cx);
        let command_form = self.model.submit.is_some() && !self.model.is_wallpaper_picker();
        let mut pal = workspace_palette(cx);
        let theme = crate::ActiveThemeState::for_window(_window, cx);
        let form_border = theme.and_then(|t|t.tokens.color_opt("--te-settings-border"));
        if command_form {
            pal.fg=theme.and_then(|t|t.tokens.color_opt("--te-settings-text")).unwrap_or(pal.fg);
            // Undefined CSS custom properties make these declarations inherit/transparent.
            // The source form uses distinct tokens from the surrounding workspace cards.
            pal.fg_muted=theme.and_then(|t|t.tokens.color_opt("--te-settings-muted")).unwrap_or(pal.fg);
            pal.card_bg=theme.and_then(|t|t.tokens.color_opt("--te-settings-card-bg")).unwrap_or_else(Hsla::transparent_black);
            pal.card_border=form_border.unwrap_or_else(Hsla::transparent_black);
        }
        let mut card = if self.model.is_wallpaper_picker(){div().w_full().flex().flex_col().gap(px(10.)).py(px(12.)).border_t_1().border_color(pal.card_border).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(crate::l(locale, "壁纸属性", "Wallpaper Properties")))}else if command_form{div().flex().flex_col().gap(px(12.)).p(px(16.)).rounded(px(12.)).bg(pal.card_bg).border(px(if form_border.is_some(){1.}else{0.})).border_color(pal.card_border).text_color(pal.fg).text_size(px(14.)).line_height(gpui::relative(1.65))}else{workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    self.model.title.clone(),
                    if locale.is_en() {
                        format!("Extension source: {}", self.model.plugin_name)
                    } else {
                        format!("扩展来源: {}", self.model.plugin_name)
                    },
                    &pal,
                ))
                .child(badge_pill(
                    if locale.is_en() {
                        format!("{} setting(s)", self.model.fields.len())
                    } else {
                        format!("{} 个配置项", self.model.fields.len())
                    },
                    pal.primary,
                    pal.primary_soft,
                )),
        )};
        if !self.model.notice.is_empty(){card=card.child(div().text_size(px(12.)).line_height(px(19.2)).text_color(pal.fg_muted).child(self.model.notice.clone()));}
        let mut last_sec = String::new();
        for field in &self.model.fields {
            if self.model.is_wallpaper_picker() && field.key.starts_with("wet.") {
                card=card.child(div().pt(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(field.value.clone()));
                continue;
            }
            if field.section != last_sec && !(self.model.submit.is_some() && field.section=="常规") && !self.model.is_wallpaper_picker() {
                let separated = !last_sec.is_empty();
                last_sec = field.section.clone();
                let sec_label = if locale.is_en() && last_sec == "常规" {
                    "General".to_string()
                } else {
                    last_sec.clone()
                };
                card = card.child(
                    div()
                        .when(command_form && separated, |d|d.pt(px(14.)).border_t(px(if form_border.is_some(){1.}else{0.})).border_color(pal.card_border))
                        .when(command_form, |d|d.line_height(gpui::relative(1.18)))
                        .when(!command_form, |d|d.pt(px(6.)))
                        .text_size(px(if command_form {14.} else {12.}))
                        .font_weight(if command_form {FontWeight::BOLD} else {FontWeight::SEMIBOLD})
                        .text_color(if command_form {pal.fg} else {pal.primary})
                        .child(sec_label),
                );
            }

            let pid = self.model.owner();
            let fkey = field.key.clone();
            let on_chg = self.actions.on_change_field.clone();

            if command_form && matches!(field.kind,PluginFieldKind::Color|PluginFieldKind::Range){card=card.child(precision::row(field,pid.clone(),&self.actions,self.model.resetting,self.tier,&pal,_window,cx));continue;}
            if command_form && field.kind == PluginFieldKind::Toggle {
                let desktop = _window.viewport_size().width > px(760.);
                let mut label = div().flex().flex_col().gap(px(2.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.fg).child(field.label.clone()));
                if !field.description.is_empty() {label=label.child(div().text_size(px(11.5)).line_height(px(16.675)).text_color(pal.fg_muted).child(field.description.clone()));}
                let row=if desktop {div().flex().items_center().gap(px(16.))}else{div().flex().flex_col().gap(px(7.))};
                let label=if desktop{label.w(px(220.)).flex_shrink_0()}else{label};
                card=card.child(row.child(label).child(BohrSwitch::new(format!("{}-pf-{}",self.id,field.key),field.value=="true").disabled(self.model.busy).on_toggle(move|value,w,c|{if let Some(cb)=&on_chg{cb(pid.clone(),fkey.clone(),value.to_string(),w,c)}})));
                continue;
            }

            if command_form && field.kind == PluginFieldKind::Button {
                let command=self.model.button_command(field);let callback=self.actions.on_button_action.clone();
                let audit=format!("settings-plugin-{}-{}-action-{}",self.model.plugin_id,self.model.panel_id,field.key);
                let button=plugin_settings_button(audit,field.label.clone(),self.model.busy,&pal,_window,cx,
                    move|_,w,c|{if let Some(cb)=&callback{cb(pid.clone(),fkey.clone(),command.clone(),w,c)}});
                let desktop=_window.viewport_size().width>px(760.);
                let mut action=div().flex().flex_col().when(desktop,|d|d.w(px(220.)));
                // The source button and <small> share an inline formatting context.
                // Use the same line breaker as GPUI text to reserve the button's width
                // on the first line, preserving complete Unicode descriptions.
                let mut prefix=0;
                if desktop && !field.description.is_empty() {
                    let mut label_style=_window.text_style();label_style.font_weight=FontWeight::SEMIBOLD;
                    let width=_window.text_system().shape_line(field.label.clone().into(),px(14.),&[label_style.to_run(field.label.len())],None).width()+px(28.);
                    let fragments=[gpui::LineFragment::element(width,1),gpui::LineFragment::text(&field.description)];
                    let mut wrapper=cx.text_system().line_wrapper(_window.text_style().font(),px(11.666667));
                    prefix=wrapper.wrap_line(&fragments,px(220.),gpui::IndentAdjustment::NoIndent).next()
                        .map_or(field.description.len(),|boundary|boundary.ix.saturating_sub(1));
                }
                let mut first=div().flex().items_center().child(button);
                if prefix>0 {first=first.child(div().text_size(px(11.666667)).line_height(px(23.1)).child(field.description[..prefix].to_owned()));}
                action=action.child(first);
                if prefix<field.description.len(){action=action.child(div().text_size(px(11.666667)).line_height(px(23.1)).child(field.description[prefix..].to_owned()));}
                card=card.child(action);continue;
            }

            if self.model.submit.is_some() && matches!(field.kind,PluginFieldKind::Text|PluginFieldKind::Password|PluginFieldKind::Url|PluginFieldKind::Select) {
                let mut label=div().flex().flex_col().gap(px(2.)).child(div().flex().gap(px(3.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.fg).child(field.label.clone()).when(field.required,|d|d.child(div().text_color(pal.danger).child("*"))));
                if !field.description.is_empty(){label=label.child(div().text_size(px(11.5)).line_height(px(16.675)).text_color(pal.fg_muted).child(field.description.clone()));}
                let mut row=div().flex();let desktop=_window.viewport_size().width>px(760.);
                if desktop{row=row.items_center().gap(px(16.));label=label.w(px(if self.model.is_wallpaper_picker(){150.}else{220.})).flex_shrink_0()}else{row=row.flex_col().gap(px(7.))}
                let id=SharedString::from(format!("{}-pf-{}",self.id,field.key));
                let control=if field.kind==PluginFieldKind::Select{
                    let key=format!("{}:{}",pid,field.key);let open=self.model.open_select_key.as_deref()==Some(key.as_str());let toggle=self.actions.on_toggle_select.clone();
                    BohrSelect::new(id,field.value.clone(),field.options.iter().map(|o|SelectOption::new(o.value.clone(),o.label.clone())).collect()).w_full().when(command_form,|select|select.settings_style().css_classes(&["preview-select"]).accessible_label(field.label.clone())).open(open).disabled(self.model.busy)
                    .on_toggle(move|active,w,c|{if let Some(cb)=&toggle{cb(active.then(||key.clone()),w,c)}})
                    .on_select(move|val,w,c|{if let Some(cb)=&on_chg{cb(pid.clone(),fkey.clone(),val.to_string(),w,c)}}).into_any_element()
                }else{
                    BohrInput::new(id,field.value.clone()).w_full().when(command_form,|input|input.rounded(px(8.)).disabled(self.model.busy)).placeholder(field.placeholder.clone()).masked(field.kind==PluginFieldKind::Password)
                    .on_change(move|val,w,c|{if let Some(cb)=&on_chg{cb(pid.clone(),fkey.clone(),val,w,c)}}).into_any_element()
                };
                let slot=if desktop{div().flex_1().min_w_0()}else{div().w_full()};
                let audit=format!("settings-plugin-{}-{}-field-{}",self.model.plugin_id,self.model.panel_id,field.key);
                card=card.child(row.child(label).child(slot.on_children_prepainted(move|bounds,_,cx|crate::audit::record(audit.clone(),bounds,cx)).child(control)));continue
            }
            match field.kind {
                PluginFieldKind::Toggle => {
                    let checked = field.value == "true";
                    card = card.child(labeled_switch_row(
                        format!("{}-pf-{}", self.id, field.key),
                        field.label.clone(),
                        field.description.clone(),
                        checked,
                        false,
                        move |next, w, a| {
                            if let Some(cb) = &on_chg {
                                cb(
                                    pid.clone(),
                                    fkey.clone(),
                                    if next { "true" } else { "false" }.into(),
                                    w,
                                    a,
                                );
                            }
                        },
                        &pal,
                    ));
                }
                PluginFieldKind::Range => {
                    let current = field.value.parse::<f64>().unwrap_or(field.min);
                    card = card.child(labeled_slider_row(
                        format!("{}-pf-{}", self.id, field.key),
                        field.label.clone(),
                        field.unit.clone(),
                        current,
                        field.min,
                        field.max,
                        field.step,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_chg {
                                cb(pid.clone(), fkey.clone(), v.to_string(), w, a);
                            }
                        },
                        &pal,
                    ));
                }
                PluginFieldKind::Select => {
                    let opts: Vec<SelectOption> = field
                        .options
                        .iter()
                        .map(|o| SelectOption::new(o.value.clone(), o.label.clone()))
                        .collect();
                    let open = self.model.open_select_key.as_deref() == Some(field.key.as_str());
                    let fk_open = field.key.clone();
                    let on_tog = self.actions.on_toggle_select.clone();
                    card = card.child(labeled_select_row(
                        format!("{}-pf-{}", self.id, field.key),
                        field.label.clone(),
                        field.description.clone(),
                        field.value.clone(),
                        opts,
                        open,
                        false,
                        move |is_open, w, a| {
                            if let Some(cb) = &on_tog {
                                cb(is_open.then(|| fk_open.clone()), w, a);
                            }
                        },
                        move |val, w, a| {
                            if let Some(cb) = &on_chg {
                                cb(pid.clone(), fkey.clone(), val.to_string(), w, a);
                            }
                        },
                        &pal,
                    ));
                }
                PluginFieldKind::Button => {
                    let on_btn = self.actions.on_button_action.clone();
                    let cmd = self.model.button_command(field);
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.fg)
                                            .child(field.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(pal.fg_muted)
                                            .child(field.description.clone()),
                                    ),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-pb-{}", self.id, field.key),
                                    field.label.clone(),
                                )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .disabled(self.model.busy)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_btn {
                                        cb(pid.clone(), fkey.clone(), cmd.clone(), w, a);
                                    }
                                }),
                            ),
                    );
                }
                PluginFieldKind::Text
                | PluginFieldKind::Password
                | PluginFieldKind::Url
                | PluginFieldKind::Color => {
                    let ph = if field.kind == PluginFieldKind::Password {
                        crate::l(
                            locale,
                            "输入新密钥（不会回显已保存凭据）",
                            "Enter new secret (stored credentials are never echoed)",
                        )
                        .to_string()
                    } else {
                        field.placeholder.clone()
                    };
                    card = card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.fg)
                                    .child(field.label.clone()),
                            )
                            .child(
                                BohrInput::new(
                                    format!("{}-pf-{}", self.id, field.key),
                                    field.value.clone(),
                                )
                                .placeholder(ph)
                                .masked(field.kind == PluginFieldKind::Password)
                                .on_change(move |v, w, a| {
                                    if let Some(cb) = &on_chg {
                                        cb(pid.clone(), fkey.clone(), v, w, a);
                                    }
                                }),
                            ),
                    );
                }
            }
        }

        if let Some(submit)=&self.model.submit && !self.model.is_wallpaper_picker(){
            let mut footer=div().flex().items_center().justify_end().gap(px(10.));
            for (key,title,cmd) in [("$reset",crate::l(locale, "恢复默认", "Reset Defaults"),self.model.reset.as_ref()),("$submit",crate::l(locale, "保存设置", "Save Settings"),(!self.model.live).then_some(submit))]{
                let Some(cmd)=cmd.cloned()else{continue};let owner=self.model.owner();let callback=self.actions.on_button_action.clone();
                let audit=format!("settings-plugin-{}-{}-{}",self.model.plugin_id,self.model.panel_id,&key[1..]);
                let button=plugin_settings_button(audit,title,self.model.busy,&pal,_window,cx,move|_,w,a|{if let Some(cb)=&callback{cb(owner.clone(),key.into(),cmd.clone(),w,a)}});
                footer=footer.child(button);
            }
            if self.model.live{footer=footer.child(crate::l(locale, "修改后会自动保存并立即生效", "Changes save and take effect automatically"))}
            if !self.model.feedback.is_empty() && self.model.feedback!=self.model.notice {card=card.child(div().text_size(px(12.)).child(self.model.feedback.clone()));}
            card=card.child(footer);
        }
        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDebugCollectorSnapshot {
    process_id: u32,
    status: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDebugCrashSnapshot {
    main: String,
    native: String,
    dumps: usize,
    dump_bytes: u64,
    collectors: Vec<SystemDebugCollectorSnapshot>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDebugPendingExportSnapshot {
    destination: String,
    include_crashes: bool,
    error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDebugProcessSnapshot {
    role: String,
    alive: bool,
    capture_state: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDebugSessionSnapshot {
    id: String,
    started_at_ms: i64,
    state: String,
    capture_crashes: bool,
    bytes: u64,
    dropped_events: u64,
    warnings: Vec<String>,
    crashes: Option<SystemDebugCrashSnapshot>,
    pending_export: Option<SystemDebugPendingExportSnapshot>,
    processes: Vec<SystemDebugProcessSnapshot>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SystemDiagnosticsUiSnapshot {
    telemetry_enabled: bool,
    capture_crashes: bool,
    include_crashes: bool,
    debug_busy: bool,
    debug_busy_action: String,
    resident_bytes: Option<u64>,
    resident_error: String,
    resident_warnings: Vec<String>,
    resident_dropped_events: u64,
    debug: Option<SystemDebugSessionSnapshot>,
}

impl Default for SystemDiagnosticsUiSnapshot {
    fn default() -> Self {
        Self {
            telemetry_enabled: true,
            capture_crashes: false,
            include_crashes: false,
            debug_busy: false,
            debug_busy_action: String::new(),
            resident_bytes: None,
            resident_error: String::new(),
            resident_warnings: Vec::new(),
            resident_dropped_events: 0,
            debug: None,
        }
    }
}

fn read_diagnostics_ui_snapshot(data_dir: &str) -> Option<SystemDiagnosticsUiSnapshot> {
    if data_dir.trim().is_empty() {
        return None;
    }
    let path = std::path::Path::new(data_dir)
        .join("logs")
        .join("debug-sessions")
        .join("ui-status.json");
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<SystemDiagnosticsUiSnapshot>(&raw).ok()
}

fn now_epoch_ms_u64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[derive(Default)]
struct SystemUiState {
    local_plugin_open: bool,
    local_dev_open: bool,
    diag_snapshot: SystemDiagnosticsUiSnapshot,
    diag_loaded_at: Option<Instant>,
    diag_data_dir: String,
    local_capture_crashes: bool,
    local_include_crashes: bool,
    last_debug_id: String,
}

impl SettingsPageView {
    pub(super) fn render_system(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let sys = &m.system;
        let dark = sc.dark;
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };

        let border_c =
            Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let control_shadow = vec![gpui::BoxShadow {
            color: Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let has_cb = self.actions.on_system.is_some();
        let has_bool_cb = self.actions.on_toggle_bool.is_some();
        let ui_state =
            window.use_keyed_state("settings-system-ui", cx, |_, _| SystemUiState::default());
        let needs_diag_refresh = {
            let st = ui_state.read(cx);
            st.diag_data_dir != sys.data_dir
                || st
                    .diag_loaded_at
                    .is_none_or(|at| at.elapsed() >= Duration::from_millis(600))
        };
        if needs_diag_refresh {
            let loaded = read_diagnostics_ui_snapshot(&sys.data_dir);
            let data_dir_copy = sys.data_dir.clone();
            ui_state.update(cx, |st, _| {
                st.diag_data_dir = data_dir_copy;
                st.diag_loaded_at = Some(Instant::now());
                if let Some(snap) = loaded {
                    if let Some(ref dbg) = snap.debug
                        && dbg.id != st.last_debug_id
                    {
                        st.last_debug_id = dbg.id.clone();
                        st.local_include_crashes = dbg.capture_crashes;
                    } else if has_bool_cb {
                        st.local_include_crashes = snap.include_crashes;
                    }
                    if has_bool_cb {
                        st.local_capture_crashes = snap.capture_crashes;
                    }
                    st.diag_snapshot = snap;
                }
            });
        }
        let ui_snap = ui_state.read(cx);
        let telemetry_enabled = ui_snap.diag_snapshot.telemetry_enabled;
        let capture_crashes = if has_bool_cb {
            ui_snap.diag_snapshot.capture_crashes
        } else {
            ui_snap.local_capture_crashes
        };
        let include_crashes = if has_bool_cb {
            ui_snap.diag_snapshot.include_crashes
        } else {
            ui_snap.local_include_crashes
        };
        let diag_busy = sys.diagnostics_busy || ui_snap.diag_snapshot.debug_busy;
        let debug_busy_action = ui_snap.diag_snapshot.debug_busy_action.clone();
        let resident_bytes = ui_snap
            .diag_snapshot
            .resident_bytes
            .unwrap_or(sys.log_bytes);
        let resident_error = ui_snap.diag_snapshot.resident_error.clone();
        let resident_warnings = ui_snap.diag_snapshot.resident_warnings.clone();
        let resident_dropped_events = ui_snap.diag_snapshot.resident_dropped_events;
        let debug_snap = ui_snap.diag_snapshot.debug.clone();
        let plugin_anchor_open = m.active_anchor.as_deref() == Some("plugin-settings");
        let dev_anchor_open = matches!(
            m.active_anchor.as_deref(),
            Some("developer-options" | "developer-mode")
        );
        let plugin_open = if has_cb {
            sys.plugin_settings_open || plugin_anchor_open
        } else {
            sys.plugin_settings_open || ui_snap.local_plugin_open || plugin_anchor_open
        };
        let dev_open = if has_cb {
            sys.developer_options_open || dev_anchor_open
        } else {
            sys.developer_options_open || ui_snap.local_dev_open || dev_anchor_open
        };

        let on_sys = self.actions.on_system.clone();
        let emit_sys = |cmd: SystemSettingsCommand| {
            let cb = on_sys.clone();
            move |w: &mut Window, a: &mut App| {
                if let Some(cb) = &cb {
                    cb(cmd.clone(), w, a);
                }
            }
        };
        let on_bool = self.actions.on_toggle_bool.clone();
        let ui_for_tel = ui_state.clone();
        let on_tel_bool = on_bool.clone();

        // 1. 运行与性能 (Hardware Acceleration + Telemetry + Afterglow)
        let enter = self.actions.on_window_lifecycle.clone();
        let auto_menu = self.actions.on_window_lifecycle.clone();
        let auto_value = self.actions.on_window_lifecycle.clone();
        pane = pane
            .child(
                div()
                    .w_full()
                    .p(px(super::helpers::CARD_INSET))
                    .rounded(px(20.0))
                    .bg(card_bg)
                    .border(border_width)
                    .border_color(border_c)
                    .shadow(control_shadow.clone())
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(super::helpers::group_heading(crate::l(locale, "运行与性能", "Runtime & Performance"), ink))
                    .child(self.target(
                        "setting-hardware-acceleration",
                        self.bool_toggle(
                            pal,
                            "hardwareAcceleration",
                            crate::l(
                                locale,
                                "GPU 硬件加速 (Direct3D 11 + GPUI 着色器)",
                                "GPU Hardware Acceleration (Direct3D 11 + GPUI Shaders)",
                            ),
                            crate::l(
                                locale,
                                "使用 GPU 加速界面渲染、动画与模糊效果；关闭时退回低功耗合成。",
                                "Use GPU acceleration for UI rendering, animations, and blur; falls back to low-power compositing when off.",
                            ),
                            m.hardware_acceleration,
                        ).border_b_1().border_color(border_c),
                    ))
                    .child(self.target(
                        "telemetry-enabled",
                        super::helpers::settings_row(
                            super::helpers::row_copy(crate::l(locale, "匿名使用统计", "Anonymous Telemetry"), crate::l(
                                locale,
                                "仅在应用启动与播放会话结束时发送匿名版本与累计听歌时长，不包含曲目信息、本地路径或账号数据。",
                                "Sends only anonymous version and cumulative listening time at launch and session end; no track info, paths, or account data.",
                            ), pal.fg, pal.fg_muted),
                            crate::controls::BohrSwitch::new(format!("{}-b-telemetryEnabled", self.id), telemetry_enabled)
                            .size(crate::controls::BohrSwitchSize::Md)
                            .accessible_name(crate::l(locale, "匿名使用统计", "Anonymous Telemetry"))
                            .on_toggle(move |v, w, a| {
                                ui_for_tel.update(a, |st, _| {
                                    st.diag_snapshot.telemetry_enabled = v;
                                    st.diag_loaded_at = None;
                                });
                                if let Some(cb) = &on_tel_bool {
                                    cb("telemetryEnabled", v, w, a);
                                }
                                w.refresh();
                            }),
                        ),
                    )),
            )
            .child(self.target("afterglow",
                workspace_card("settings-afterglow", pal)
                    .p(px(super::helpers::CARD_INSET))
                    .child(
                        div()
                            .px(px(super::helpers::ROW_INSET))
                            .flex()
                            .items_center()
                            .gap(px(24.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_size(px(15.0)).child(crate::l(
                                        locale,
                                        "余晖模式（Afterglow）",
                                        "Afterglow Mode",
                                    )))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(pal.fg_muted)
                                            .child(crate::l(
                                                locale,
                                                "卸载界面后，音乐由原生音频引擎继续播放。可用托盘或 Ctrl+Shift+E 恢复；快捷键被占用时使用回退组合。",
                                                "Unloads the UI while native audio keeps playing. Restore from tray or Ctrl+Shift+E (or fallback hotkey if busy).",
                                            )),
                                    ),
                            )
                            .child(
                                BohrButton::new(
                                    "settings-enter-afterglow",
                                    crate::l(locale, "立即进入", "Enter Now"),
                                )
                                    .flex_shrink_0()
                                    .disabled(!m.window_lifecycle.ready)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &enter {
                                            cb(WindowLifecycleCommand::EnterAfterglow, w, a);
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(24.0))
                            .py(px(16.0))
                            .px(px(super::helpers::ROW_INSET))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().child(crate::l(locale, "自动进入", "Auto Enter")))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(pal.fg_muted)
                                            .child(crate::l(
                                                locale,
                                                "最小化或隐藏到托盘时卸载界面。关闭到迷你播放器时不触发。",
                                                "Unload the UI when minimized or hidden to tray. Does not trigger when closing to mini player.",
                                            )),
                                    ),
                            )
                            .child(
                                BohrSelect::new(
                                    "settings-afterglow-auto",
                                    m.window_lifecycle.auto_entry.clone(),
                                    vec![
                                        SelectOption::new("off", crate::l(locale, "关闭", "Off")),
                                        SelectOption::new(
                                            "minimize",
                                            crate::l(locale, "仅最小化时", "On Minimize Only"),
                                        ),
                                        SelectOption::new(
                                            "hide",
                                            crate::l(locale, "仅隐藏到托盘时", "On Hide to Tray Only"),
                                        ),
                                        SelectOption::new(
                                            "minimizeOrHide",
                                            crate::l(
                                                locale,
                                                "最小化或隐藏时",
                                                "On Minimize or Hide",
                                            ),
                                        ),
                                    ],
                                )
                                .w(px(200.0))
                                .flex_shrink_0()
                                .open(m.window_lifecycle.auto_menu)
                                .on_toggle(move |open, w, a| {
                                    if let Some(cb) = &auto_menu {
                                        cb(WindowLifecycleCommand::AutoMenu(open), w, a);
                                    }
                                })
                                .on_select(move |value, w, a| {
                                    if let Some(cb) = &auto_value {
                                        cb(
                                            WindowLifecycleCommand::AutoEntry(value.to_string()),
                                            w,
                                            a,
                                        );
                                    }
                                }),
                            ),
                    )
                    .child(self.bool_toggle(
                        pal,
                        "unloadHiddenMainWindow",
                        crate::l(
                            locale,
                            "后台自动释放主窗口内存",
                            "Auto-Release Main Window Memory in Background",
                        ),
                        crate::l(
                            locale,
                            "隐藏主窗口满 30 秒后释放主界面；迷你播放器、桌面歌词与系统媒体控制继续运行。",
                            "Releases the main UI 30 seconds after hiding; mini player, desktop lyrics, and system media controls keep running.",
                        ),
                        m.window_lifecycle.unload_hidden,
                    )),
            ));

        // 2. 日志与问题排查 (`DiagnosticsSettingsSection`)
        let act_open_logs = emit_sys(SystemSettingsCommand::OpenLogsDir);
        let on_note_chg = on_sys.clone();
        let act_mark = emit_sys(SystemSettingsCommand::MarkProblem);
        let act_export_diag = emit_sys(SystemSettingsCommand::ExportDiagnostics);
        let act_clear_logs = emit_sys(SystemSettingsCommand::ClearHistoryLogs);

        let checkbox_row = |el_id: String,
                            label: &'static str,
                            checked: bool,
                            disabled: bool,
                            on_click: Rc<dyn Fn(bool, &mut Window, &mut App)>| {
            let next = !checked;
            let box_border = if checked {
                pal.primary
            } else {
                Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.28)
            };
            div()
                .id(ElementId::Name(SharedString::from(el_id)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .when(!disabled, |d| {
                    d.cursor_pointer().on_click(move |_, w, a| on_click(next, w, a))
                })
                .when(disabled, |d| d.opacity(0.55))
                .child(
                    div()
                        .size(px(16.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(box_border)
                        .bg(if checked {
                            pal.primary
                        } else {
                            Hsla::transparent_black()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(checked, |d| {
                            d.child(prime_icon("check", px(10.0), Hsla::white()))
                        }),
                )
                .child(div().text_size(px(12.5)).text_color(ink).child(label))
        };

        let active_debug = debug_snap
            .as_ref()
            .filter(|d| d.state != "ended")
            .cloned();
        let ended_debug = debug_snap
            .as_ref()
            .filter(|d| d.state == "ended")
            .cloned();

        let mut debug_section = div()
            .w_full()
            .pt(px(8.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(if active_debug.is_some() {
                                crate::l(locale, "调试会话进行中", "Debug Session Active")
                            } else {
                                crate::l(
                                    locale,
                                    "复现问题并收集调试日志",
                                    "Reproduce Issue & Collect Debug Logs",
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "记录完整本地路径、模块和调用过程，帮助定位问题。",
                                "Records full local paths, modules, and call traces to help diagnose issues.",
                            )),
                    ),
            );

        if let Some(ref dbg) = active_debug {
            let elapsed_mins = ((now_epoch_ms_u64() - dbg.started_at_ms).max(0)) / 60_000;
            debug_section = debug_section.child(
                div()
                    .text_size(px(12.5))
                    .text_color(ink)
                    .child(if locale.is_en() {
                        format!(
                            "Recorded {elapsed_mins} min · {:.1} MiB / 1 GiB",
                            dbg.bytes as f64 / 1_048_576.0
                        )
                    } else {
                        format!(
                            "已记录 {elapsed_mins} 分钟 · {:.1} MiB / 1 GiB",
                            dbg.bytes as f64 / 1_048_576.0
                        )
                    }),
            );
            if dbg.capture_crashes {
                let dumps = dbg.crashes.as_ref().map(|c| c.dumps).unwrap_or(0);
                debug_section = debug_section.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!(
                                "{dumps} crash dump(s) saved; app will restart when finishing capture."
                            )
                        } else {
                            format!("崩溃转储已保存 {dumps} 份，结束取证时会重启。")
                        }),
                );
                if let Some(ref crashes) = dbg.crashes {
                    let main_label = match crashes.main.as_str() {
                        "disabled" => crate::l(locale, "未启用", "Disabled"),
                        "pending" => crate::l(locale, "等待重启", "Pending Restart"),
                        "active" => crate::l(locale, "已启用", "Active"),
                        "stopped" => crate::l(locale, "已关闭", "Stopped"),
                        "failed" => crate::l(locale, "启用失败", "Failed"),
                        _ => crate::l(locale, "未启用", "Disabled"),
                    };
                    let native_text = if crashes.native == "unsupported" {
                        crate::l(locale, "此平台暂未覆盖", "Not covered on this platform")
                            .to_string()
                    } else {
                        let attached = crashes
                            .collectors
                            .iter()
                            .filter(|c| c.status == "attached")
                            .count();
                        if locale.is_en() {
                            format!("{attached} attached")
                        } else {
                            format!("{attached} 个已附加")
                        }
                    };
                    debug_section = debug_section.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "Main process collector: {main_label} · Audio service: {native_text}"
                                )
                            } else {
                                format!(
                                    "主进程采集器：{main_label} · 音频服务进程：{native_text}"
                                )
                            }),
                    );
                }
            }
            if !dbg.processes.is_empty() {
                let active_procs = dbg
                    .processes
                    .iter()
                    .filter(|p| p.alive && p.capture_state.as_deref() == Some("active"))
                    .count();
                let alive_procs = dbg.processes.iter().filter(|p| p.alive).count();
                debug_section = debug_section.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!("Service log confirmed: {active_procs} / {alive_procs}")
                        } else {
                            format!("服务日志确认：{active_procs} / {alive_procs}")
                        }),
                );
            }
            if dbg.dropped_events > 0 {
                debug_section = debug_section.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.warning)
                        .child(if locale.is_en() {
                            format!(
                                "{} debug record(s) omitted due to size or write limits.",
                                dbg.dropped_events
                            )
                        } else {
                            format!(
                                "{} 条调试记录因容量或写入限制未保存。",
                                dbg.dropped_events
                            )
                        }),
                );
            }
            for warning in &dbg.warnings {
                debug_section = debug_section.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.warning)
                        .child(warning.clone()),
                );
            }
            if dbg.capture_crashes {
                let ui_inc = ui_state.clone();
                let on_inc = on_bool.clone();
                debug_section = debug_section.child(checkbox_row(
                    format!("{}-diag-include-crashes", self.id),
                    crate::l(
                        locale,
                        "导出时包含崩溃转储（可能含敏感内存片段）",
                        "Include crash dumps on export (may contain sensitive memory)",
                    ),
                    include_crashes,
                    diag_busy,
                    Rc::new(move |next, w, a| {
                        ui_inc.update(a, |st, _| {
                            st.local_include_crashes = next;
                            st.diag_snapshot.include_crashes = next;
                            st.diag_loaded_at = None;
                        });
                        if let Some(cb) = &on_inc {
                            cb("debugIncludeCrashes", next, w, a);
                        }
                        w.refresh();
                    }),
                ));
            }
            let ui_fin = ui_state.clone();
            let on_fin = on_bool.clone();
            debug_section = debug_section.child(
                div().flex().child(
                    BohrButton::new(
                        format!("{}-diag-finish", self.id),
                        if diag_busy && debug_busy_action == "finish" {
                            crate::l(locale, "正在结束并导出…", "Finishing & Exporting…")
                        } else {
                            crate::l(locale, "结束并导出调试包", "Finish & Export Debug Bundle")
                        },
                    )
                    .variant(BohrButtonVariant::Soft)
                    .size(BohrButtonSize::Sm)
                    .disabled(diag_busy)
                    .on_click(move |_, w, a| {
                        ui_fin.update(a, |st, _| st.diag_loaded_at = None);
                        if let Some(cb) = &on_fin {
                            cb("debugFinishSession", true, w, a);
                        }
                    }),
                ),
            );
        } else {
            let ui_cap = ui_state.clone();
            let on_cap = on_bool.clone();
            let ui_start = ui_state.clone();
            let on_start = on_bool.clone();
            debug_section = debug_section
                .child(checkbox_row(
                    format!("{}-diag-capture-crashes", self.id),
                    crate::l(
                        locale,
                        "启用崩溃取证（开始和结束时需要重启）",
                        "Enable crash forensics (requires restart at start & finish)",
                    ),
                    capture_crashes,
                    diag_busy,
                    Rc::new(move |next, w, a| {
                        ui_cap.update(a, |st, _| {
                            st.local_capture_crashes = next;
                            st.diag_snapshot.capture_crashes = next;
                            st.diag_loaded_at = None;
                        });
                        if let Some(cb) = &on_cap {
                            cb("debugCaptureCrashes", next, w, a);
                        }
                        w.refresh();
                    }),
                ))
                .child(
                    div().flex().child(
                        BohrButton::new(
                            format!("{}-diag-start", self.id),
                            if capture_crashes {
                                crate::l(locale, "重启并开始取证", "Restart & Start Capture")
                            } else {
                                crate::l(locale, "开始调试", "Start Debugging")
                            },
                        )
                        .variant(BohrButtonVariant::Soft)
                        .size(BohrButtonSize::Sm)
                        .disabled(diag_busy)
                        .on_click(move |_, w, a| {
                            ui_start.update(a, |st, _| st.diag_loaded_at = None);
                            if let Some(cb) = &on_start {
                                cb("debugStartSession", true, w, a);
                            }
                        }),
                    ),
                );
            if let Some(ref ended) = ended_debug {
                debug_section = debug_section.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(crate::l(
                            locale,
                            "上次会话已结束，记录仍保存在本机。",
                            "Previous session ended; records are still stored locally.",
                        )),
                );
                if let Some(ref pending) = ended.pending_export
                    && let Some(ref err) = pending.error
                    && !err.is_empty()
                {
                    debug_section = debug_section.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.danger)
                            .child(if locale.is_en() {
                                format!("Export failed: {err}")
                            } else {
                                format!("导出失败：{err}")
                            }),
                    );
                }
                if ended.capture_crashes {
                    let ui_inc2 = ui_state.clone();
                    let on_inc2 = on_bool.clone();
                    debug_section = debug_section.child(checkbox_row(
                        format!("{}-diag-reexport-crashes", self.id),
                        crate::l(locale, "包含崩溃转储", "Include crash dumps"),
                        include_crashes,
                        diag_busy,
                        Rc::new(move |next, w, a| {
                            ui_inc2.update(a, |st, _| {
                                st.local_include_crashes = next;
                                st.diag_snapshot.include_crashes = next;
                                st.diag_loaded_at = None;
                            });
                            if let Some(cb) = &on_inc2 {
                                cb("debugIncludeCrashes", next, w, a);
                            }
                            w.refresh();
                        }),
                    ));
                }
                let ui_reexp = ui_state.clone();
                let on_reexp = on_bool.clone();
                debug_section = debug_section.child(
                    div().flex().child(
                        BohrButton::new(
                            format!("{}-diag-reexport", self.id),
                            crate::l(locale, "重新导出上次调试包", "Re-export Last Debug Bundle"),
                        )
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .disabled(diag_busy)
                        .on_click(move |_, w, a| {
                            ui_reexp.update(a, |st, _| st.diag_loaded_at = None);
                            if let Some(cb) = &on_reexp {
                                cb("debugReexportLast", true, w, a);
                            }
                        }),
                    ),
                );
            }
        }

        let mut resident_copy = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .flex_1()
            .min_w(px(200.0))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .child(if resident_error.is_empty() {
                        crate::l(locale, "常驻日志已开启", "Resident Logging Enabled")
                    } else {
                        crate::l(locale, "日志保存遇到问题", "Log Saving Issue")
                    }),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(if locale.is_en() {
                        format!(
                            "Used {:.1} MiB · Max 256 MiB · Keeps last 7 days{}",
                            resident_bytes as f64 / 1_048_576.0,
                            if sys.logs_dir.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", sys.logs_dir)
                            }
                        )
                    } else {
                        format!(
                            "已使用 {:.1} MiB · 最多 256 MiB · 保留最近 7 天{}",
                            resident_bytes as f64 / 1_048_576.0,
                            if sys.logs_dir.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", sys.logs_dir)
                            }
                        )
                    }),
            );
        if !resident_error.is_empty() {
            resident_copy = resident_copy.child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.danger)
                    .child(resident_error),
            );
        }
        for w_msg in resident_warnings {
            resident_copy = resident_copy.child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.warning)
                    .child(w_msg),
            );
        }
        if resident_dropped_events > 0 {
            resident_copy = resident_copy.child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.warning)
                    .child(if locale.is_en() {
                        format!(
                            "{resident_dropped_events} log entry(s) omitted due to size or write limits; noted in bundle."
                        )
                    } else {
                        format!(
                            "有 {resident_dropped_events} 条记录因容量或写入限制未保存，诊断包中会注明。"
                        )
                    }),
            );
        }

        let mut diag_card = div()
            .w_full()
            .p(px(22.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow.clone())
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::l(locale, "日志与问题排查", "Logs & Troubleshooting")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "运行日志会自动保存在本机。遇到问题后可以记下时间，并导出诊断包用于排查。",
                                "Runtime logs are saved locally. Mark the timestamp after an issue and export a diagnostics bundle.",
                            )),
                    ),
            )
            .child(debug_section)
            .child(
                div()
                    .w_full()
                    .py(px(10.0))
                    .border_t_1()
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(resident_copy)
                    .child(
                        BohrButton::new(
                            format!("{}-sys-open-logs", self.id),
                            crate::l(locale, "打开日志目录", "Open Logs Folder"),
                        )
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Sm)
                            .disabled(diag_busy)
                            .on_click(move |_, w, a| act_open_logs(w, a)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(crate::l(locale, "问题说明（可选）", "Problem Note (Optional)")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "例如“切到下一首后没有声音”，无需填写歌曲地址或账号信息。",
                                "e.g., \"No audio after skipping to next track\" — no track paths or account details needed.",
                            )),
                    )
                    .child(
                        BohrInput::new(
                            format!("{}-diag-note-{}", self.id, sys.problem_note_revision),
                            sys.problem_note.clone(),
                        )
                        .placeholder(crate::l(
                            locale,
                            "描述刚刚发生的问题",
                            "Describe what just happened",
                        ))
                        .max_length(1024)
                        .disabled(diag_busy)
                        .on_change(move |val, w, a| {
                            if let Some(cb) = &on_note_chg {
                                cb(SystemSettingsCommand::SetProblemNote(val), w, a);
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        BohrButton::new(
                                            format!("{}-diag-mark", self.id),
                                            crate::l(locale, "标记刚刚发生的问题", "Mark Recent Issue"),
                                        )
                                        .variant(BohrButtonVariant::Secondary)
                                        .size(BohrButtonSize::Sm)
                                        .disabled(diag_busy)
                                        .on_click(move |_, w, a| act_mark(w, a)),
                                    )
                                    .child(
                                        BohrButton::new(
                                            format!("{}-diag-export", self.id),
                                            if diag_busy {
                                                crate::l(
                                                    locale,
                                                    "正在导出诊断包…",
                                                    "Exporting Diagnostics…",
                                                )
                                            } else if active_debug.is_some() {
                                                crate::l(
                                                    locale,
                                                    "导出当前调试包",
                                                    "Export Current Debug Bundle",
                                                )
                                            } else {
                                                crate::l(
                                                    locale,
                                                    "导出诊断包",
                                                    "Export Diagnostics",
                                                )
                                            },
                                        )
                                        .variant(BohrButtonVariant::Primary)
                                        .size(BohrButtonSize::Sm)
                                        .disabled(diag_busy)
                                        .on_click(move |_, w, a| act_export_diag(w, a)),
                                    ),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-diag-clear", self.id),
                                    crate::l(locale, "清理历史日志", "Clear Old Logs"),
                                )
                                .variant(BohrButtonVariant::Ghost)
                                .size(BohrButtonSize::Sm)
                                .disabled(diag_busy)
                                .on_click(move |_, w, a| act_clear_logs(w, a)),
                            ),
                    ),
            );
        if !sys.diagnostics_error.is_empty() {
            diag_card = diag_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.danger)
                    .child(sys.diagnostics_error.clone()),
            );
        } else if !sys.diagnostics_notice.is_empty() {
            diag_card = diag_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.success)
                    .child(sys.diagnostics_notice.clone()),
            );
        }
        diag_card = diag_card.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(6.0))
                .child(div().pt(px(2.0)).child(prime_icon("shield", px(12.0), muted)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(crate::l(
                            locale,
                            "常驻日志会脱敏个人路径；调试日志保留完整本地路径。文本日志过滤认证信息，崩溃转储可能含敏感内存片段。文件不会自动上传。",
                            "Resident logs redact personal paths; debug logs retain full local paths. Text logs filter credentials, while crash dumps may contain sensitive memory. Files are never uploaded automatically.",
                        )),
                ),
        );

        // 3. 备份与恢复 (`BackupAndResetSettingsSection` + `PersonalBackupSection`)
        let act_exp_set = emit_sys(SystemSettingsCommand::ExportSettingsBackup);
        let act_imp_set = emit_sys(SystemSettingsCommand::ImportSettingsBackup);

        let on_reset_group = self.actions.on_reset_group.clone();

        let reset_groups: [(&'static str, &'static str); 4] = [
            ("appearance", crate::l(locale, "外观与播放条", "Appearance & Player Bar")),
            ("playback", crate::l(locale, "播放与音效", "Playback & Audio")),
            ("lyrics", crate::l(locale, "播放页歌词", "Player Lyrics")),
            ("desktopLyrics", crate::l(locale, "桌面歌词", "Desktop Lyrics")),
        ];
        let mut reset_btns = div().flex().flex_wrap().items_center().gap(px(8.0));
        for (gid, glabel) in reset_groups {
            let cb_rg = on_reset_group.clone();
            reset_btns = reset_btns.child(
                div().flex().on_children_prepainted(move|b,_,cx|crate::audit::record(format!("settings-file-reset-{gid}"),b,cx)).child(BohrButton::new(format!("{}-reset-{gid}", self.id), glabel)
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .disabled(sys.backup_busy)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &cb_rg {
                            cb(gid, w, a);
                        }
                    })),
            );
        }

        let cb=on_sys.clone();
        let personal_box=super::personal_backup_view::panel_with_motion(&sys.personal,std::rc::Rc::new(move|cmd,w,cx|{
            if let Some(cb)=&cb{cb(SystemSettingsCommand::PersonalBackup(cmd),w,cx);}
        }),self.tier(),window,cx);
        let mut backup_card = div()
            .w_full()
            .p(px(22.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow.clone())
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(crate::l(locale, "备份与恢复", "Backup & Restore")),
            )
            .child(self.target(
                "settings-backup",
                div()
                    .w_full()
                    .py(px(6.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .flex_1()
                            .min_w(px(220.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child(crate::l(locale, "设置备份", "Settings Backup")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "导出当前设置为 JSON，或从备份文件恢复；导入前会二次确认。",
                                        "Export current settings as JSON or restore from a backup file; requires confirmation before importing.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex().on_children_prepainted(|b,_,cx|crate::audit::record("settings-file-export".into(),b,cx)).child(BohrButton::new(format!("{}-set-export", self.id), crate::l(locale, "导出", "Export"))
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .disabled(sys.backup_busy)
                                    .on_click(move |_, w, a| act_exp_set(w, a))),
                            )
                            .child(
                                div().flex().on_children_prepainted(|b,_,cx|crate::audit::record("settings-file-import".into(),b,cx)).child(BohrButton::new(format!("{}-set-import", self.id), crate::l(locale, "导入", "Import"))
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .disabled(sys.backup_busy)
                                    .on_click(move |_, w, a| act_imp_set(w, a))),
                            ),
                    ),
            ))
            .child(self.target("personal-backup", personal_box))
            .child(self.target(
                "reset-settings",
                div()
                    .w_full()
                    .py(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child(crate::l(locale, "按分组恢复默认", "Reset Defaults by Group")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "只重置选中的设置分组，不清空媒体库、插件和本地数据。",
                                        "Resets only the selected settings group without clearing your library, plugins, or local data.",
                                    )),
                            ),
                    )
                    .child(reset_btns),
            ));
        if !sys.backup_error.is_empty() {
            backup_card = backup_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.danger)
                    .child(sys.backup_error.clone()),
            );
        } else if !sys.backup_notice.is_empty() {
            backup_card = backup_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.success)
                    .child(sys.backup_notice.clone()),
            );
        }

        // 4. 插件设置 (`plugin-settings`)
        let next_plugin = !plugin_open;
        let ui_plug = ui_state.clone();
        let on_plug_tog = on_sys.clone();
        let mut plugin_card = div()
            .w_full()
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow.clone())
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-plug-disc",
                        self.id
                    ))))
                    .w_full()
                    .px(px(22.0))
                    .py(px(16.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .on_click(move |_, w, a| {
                        ui_plug.update(a, |s, _| s.local_plugin_open = next_plugin);
                        if let Some(cb) = &on_plug_tog {
                            cb(SystemSettingsCommand::TogglePluginSettings(next_plugin), w, a);
                        }
                        w.refresh();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "插件设置", "Plugin Settings")),
                            )
                            .child(
                                div().text_size(px(12.0)).text_color(muted).child(
                                    if !m.plugin_forms.iter().any(|f|!f.is_wallpaper_picker()) {
                                        crate::l(
                                            locale,
                                            "暂无插件提供设置面板",
                                            "No plugin provides settings panels yet",
                                        )
                                        .to_string()
                                    } else {
                                        let count = m
                                            .plugin_forms
                                            .iter()
                                            .filter(|f| !f.is_wallpaper_picker())
                                            .count();
                                        if locale.is_en() {
                                            format!("{count} settings panel(s)")
                                        } else {
                                            format!("{count} 个设置面板")
                                        }
                                    },
                                ),
                            ),
                    )
                    .child(prime_icon(
                        if plugin_open {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        px(14.0),
                        muted,
                    )),
            );
        if plugin_open {
            let mut body = div()
                .w_full()
                .px(px(22.0))
                .pb(px(18.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(border_c)
                .flex()
                .flex_col()
                .gap(px(10.0));
            if !m.plugin_forms.iter().any(|f|!f.is_wallpaper_picker()) {
                body = body.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(crate::l(
                            locale,
                            "已启用的插件没有额外设置；可在插件中心管理插件。",
                            "Enabled plugins have no additional settings; manage plugins in the Plugin Center.",
                        )),
                );
            } else {
                for form in m.plugin_forms.iter().filter(|f|!f.is_wallpaper_picker()) {
                    if let Some(command)=form.reload.clone(){
                        let owner=form.owner();let callback=self.actions.plugin_forms.on_button_action.clone();
                        let audit=format!("settings-plugin-{}-{}-reload",form.plugin_id,form.panel_id);
                        body=body.child(div().flex().items_start().justify_between().gap(px(16.)).child(
                            div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(form.title.clone()))
                                .child(div().text_size(px(12.)).text_color(muted).child(if form.description.is_empty(){form.plugin_id.clone()}else{form.description.clone()}))
                        ).child(BohrButton::new(SharedString::from(audit),crate::l(locale,"重新载入","Reload")).size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary).disabled(form.busy)
                            .on_click(move|_,window,cx|{if let Some(callback)=&callback{callback(owner.clone(),"$reload".into(),command.clone(),window,cx)}})));
                    }
                    body = body.child(
                        PluginSettingsFormView::new(
                            format!("{}-pform-{}", self.id, form.panel_id),
                            form.clone(),
                        )
                        .motion_tier(self.tier()).actions(self.actions.plugin_forms.clone()),
                    );
                }
            }
            plugin_card = plugin_card.child(self.present("plugin-settings",body));
        }else{plugin_card=plugin_card.child(self.disclosure("plugin-settings",None));}

        // 5. 开发者选项 (`developer-options` + `developer-mode`)
        let next_dev = !dev_open;
        let ui_dev = ui_state.clone();
        let on_dev_tog = on_sys.clone();
        let act_open_plugins = emit_sys(SystemSettingsCommand::OpenPluginsDir);
        let mut dev_card = div()
            .w_full()
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow)
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-dev-disc",
                        self.id
                    ))))
                    .w_full()
                    .px(px(22.0))
                    .py(px(16.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .on_click(move |_, w, a| {
                        ui_dev.update(a, |s, _| s.local_dev_open = next_dev);
                        if let Some(cb) = &on_dev_tog {
                            cb(SystemSettingsCommand::ToggleDeveloperOptions(next_dev), w, a);
                        }
                        w.refresh();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "开发者选项", "Developer Options")),
                            )
                            .child(
                                div().text_size(px(12.0)).text_color(muted).child(
                                    if sys.developer_mode {
                                        crate::l(
                                            locale,
                                            "开发者模式已开启",
                                            "Developer mode enabled",
                                        )
                                    } else {
                                        crate::l(
                                            locale,
                                            "开发者模式已关闭",
                                            "Developer mode disabled",
                                        )
                                    },
                                ),
                            ),
                    )
                    .child(prime_icon(
                        if dev_open { "chevron-up" } else { "chevron-down" },
                        px(14.0),
                        muted,
                    )),
            );
        if dev_open {
            let dev_body = div()
                .w_full()
                .px(px(22.0))
                .pb(px(18.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(border_c)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(self.target(
                    "developer-mode",
                    self.bool_toggle(
                        pal,
                        "developerMode",
                        crate::l(locale, "开发者模式", "Developer Mode"),
                        crate::l(
                            locale,
                            "解锁插件中心的「从文件夹安装」，可直接装入未打包的插件目录，方便本地调试；关闭时只能安装 .tep 包。默认关闭。",
                            "Unlocks \"Install from Folder\" in the Plugin Center for unpacked local plugin directories; when off, only .tep packages can be installed. Off by default.",
                        ),
                        sys.developer_mode,
                    ),
                ))
                .child(
                    div()
                        .w_full()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(border_c)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .flex_1()
                                .min_w(px(200.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ink)
                                        .child(crate::l(
                                            locale,
                                            "插件开发目录",
                                            "Plugin Development Directory",
                                        )),
                                )
                                .child(
                                    div().text_size(px(11.5)).text_color(muted).child(
                                        if sys.plugins_dir.is_empty() {
                                            crate::l(
                                                locale,
                                                "默认数据目录 / plugins",
                                                "Default data dir / plugins",
                                            )
                                            .into()
                                        } else {
                                            sys.plugins_dir.clone()
                                        },
                                    ),
                                ),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-dev-open-plug", self.id),
                                crate::l(locale, "打开插件目录", "Open Plugins Folder"),
                            )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| act_open_plugins(w, a)),
                        ),
                );
            dev_card = dev_card.child(self.present("developer-options",dev_body));
        }else{dev_card=dev_card.child(self.disclosure("developer-options",None));}

        pane = pane
            .child(backup_card)
            .child(self.target("plugin-settings", plugin_card))
            .child(self.target("diagnostics", diag_card))
            .child(self.disclosure_flow.wrap("developer-options-card",dev_card));
        pane
    }
}

#[cfg(test)]
mod system_diagnostics_ui_tests {
    use super::*;

    #[test]
    fn command_form_preserves_unsaved_action_values_and_argumentless_reset() {
        let mut form = PluginSettingsFormModel {
            plugin_id:"com.github.iris-sci.playlist-bridge".into(),plugin_name:"歌单文件桥接".into(),panel_id:"plfile-settings".into(),title:"歌单文件桥接".into(),
            fields:vec![],open_select_key:None,submit:None,reset:None,live:false,notice:String::new(),feedback:String::new(),busy:false,resetting:false,
            description:String::new(),reload:Some("plfile.settings".into()),
        };
        assert!(form.load_command_form(&serde_json::json!({"kind":"settings-form","submitCommand":"plfile.settings","resetCommand":"plfile.settings","fields":[
            {"key":"playlistDirs","label":"歌单文件夹","type":"text","value":""},
            {"key":"importNow","label":"立即导入为本地歌单","type":"button"}
        ]})));
        let values:serde_json::Map<String,serde_json::Value>=serde_json::from_value(serde_json::json!({"playlistDirs":"D:/Unsaved","recursive":"true"})).unwrap();
        assert_eq!(form.button_command(&form.fields[1]),"plfile.settings");
        assert_eq!(form.command_arguments("importNow","plfile.settings",values.clone()),Some(vec![serde_json::json!({"action":"importNow","values":values})]));
        assert_eq!(form.command_arguments("$submit","plfile.settings",values.clone()),Some(vec![serde_json::Value::Object(values.clone())]));
        assert_eq!(form.command_arguments("$reset","plfile.settings",values.clone()),Some(vec![]));
        assert_eq!(form.command_arguments("$reload","plfile.settings",values.clone()),Some(vec![serde_json::json!({"source":"settingsPanel"})]));
        assert_eq!(form.command_arguments("importNow","not.registered",values),None);
    }

    #[test]
    fn ui_snapshot_defaults_and_reads_compact_status_file() {
        let dir = std::env::temp_dir().join(format!(
            "te-m3-sys-ui-{}-{}",
            std::process::id(),
            now_epoch_ms_u64()
        ));
        let sessions_dir = dir.join("logs").join("debug-sessions");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        std::fs::write(
            sessions_dir.join("ui-status.json"),
            r#"{
                "telemetryEnabled": false,
                "captureCrashes": true,
                "includeCrashes": true,
                "residentBytes": 2097152,
                "residentDroppedEvents": 3,
                "debug": {
                    "id": "sess-1",
                    "startedAtMs": 1700000000000,
                    "state": "active",
                    "captureCrashes": true,
                    "bytes": 1048576,
                    "crashes": { "main": "active", "native": "windows-helper", "dumps": 1, "dumpBytes": 4096, "collectors": [{ "processId": 123, "status": "attached" }] }
                }
            }"#,
        )
        .unwrap();

        let snap = read_diagnostics_ui_snapshot(&dir.to_string_lossy())
            .expect("read ui-status.json");
        assert!(!snap.telemetry_enabled);
        assert!(snap.capture_crashes);
        assert!(snap.include_crashes);
        assert_eq!(snap.resident_bytes, Some(2_097_152));
        assert_eq!(snap.resident_dropped_events, 3);
        let dbg = snap.debug.expect("debug session snapshot");
        assert_eq!(dbg.id, "sess-1");
        assert_eq!(dbg.state, "active");
        assert_eq!(dbg.crashes.as_ref().unwrap().main, "active");
        assert_eq!(dbg.crashes.as_ref().unwrap().dumps, 1);

        let empty_snap: SystemDiagnosticsUiSnapshot =
            serde_json::from_str("{}").expect("empty json defaults cleanly");
        assert!(empty_snap.telemetry_enabled);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
