//! M5c F23 Plugin Center Modals (Install Trust Confirm, Dynamic Settings Form, Rotating Logs Viewer,
//! Uninstall Confirm, Local Path Prompt), Declarative Experience Overlay, Extension Page View,
//! and Experience Console Overlay.
//!
//! Mounted inside `crates/twilight-shell/src/hub_pages.rs` via `#[path = "plugin_modals.rs"]`.
//! Every modal uses generous bottom clearance (`pb(px(120.0))`) above the floating Player Bar,
//! pinned headers/footers, scrollable bodies, and deterministic `twilight_ui::audit::record(...)` IDs.

use std::collections::BTreeMap;
use std::sync::{LazyLock, RwLock};

use gpui::prelude::*;
use gpui::{AnyElement, App, Div, FontWeight, SharedString, Window, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSwitch,
    ThemeIcon, UiLocale, l,
};

use super::{
    DeclarativeExperienceRenderer, ExperienceUiActions, ExperienceUiEvent, HubBadgeTone,
    HubPalette, PluginAction, PluginActions, hub_badge, hub_banner, make_focus_handle,
    render_secret_input,
};

pub const DEFAULT_VISIBLE_MARKET_PLUGINS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginCardExtras {
    pub compatibility_badge: Option<String>,
    pub compatibility_note: Option<String>,
    pub has_ui_pages: bool,
    pub experience_names: Vec<String>,
    pub log_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallConfirmState {
    pub source_kind: String,
    pub source_location: String,
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub sha256: Option<String>,
    pub signature_status: String,
    pub publisher: Option<String>,
    pub key_fingerprint_sha256: Option<String>,
    pub official: bool,
    pub permissions: Vec<String>,
    pub risk_warnings: Vec<String>,
    pub already_installed_version: Option<String>,
    pub built_in_blocked: bool,
    pub compatibility_note: Option<String>,
    pub staged_path: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingOptionItem {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingFieldItem {
    pub key: String,
    pub field_type: String,
    pub title: String,
    pub description: Option<String>,
    pub placeholder: Option<String>,
    pub default_value: Option<Value>,
    pub options: Vec<PluginSettingOptionItem>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsPanelCommand {
    #[serde(default)] pub open_command:Option<String>,
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub submit_command: Option<String>,
    pub reset_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginCommandForm {
    pub submit:String, pub clear:Option<String>, pub notice:Option<String>,
    pub fields:Vec<PluginSettingFieldItem>, pub values:BTreeMap<String,Value>,
    #[serde(default)] pub actions:BTreeMap<String,String>,
    #[serde(default)] pub groups:BTreeMap<String,String>,
    #[serde(default)] pub required:Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsModalState {
    #[serde(default)] pub form:Option<PluginCommandForm>,
    pub plugin_id: String,
    pub plugin_name: String,
    pub fields: Vec<PluginSettingFieldItem>,
    pub values: BTreeMap<String, Value>,
    pub panel_commands: Vec<PluginSettingsPanelCommand>,
    pub saving: bool,
    pub notice: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginLogsModalState {
    pub plugin_id: String,
    pub plugin_name: String,
    pub log_path: String,
    pub content: String,
    pub loading: bool,
    pub notice: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUninstallModalState {
    pub plugin_id: String,
    pub plugin_name: String,
    pub version: String,
    pub built_in: bool,
    pub remove_data: bool,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPathPromptState {
    pub kind: String,
    pub path_input: String,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PluginModalState {
    InstallConfirm(PluginInstallConfirmState),
    Settings(PluginSettingsModalState),
    Logs(PluginLogsModalState),
    Uninstall(PluginUninstallModalState),
    PathPrompt(PluginPathPromptState),
}

impl PluginModalState {
    pub const fn modal_kind_label(&self) -> &'static str {
        match self {
            Self::InstallConfirm(_) => "install-confirm",
            Self::Settings(_) => "settings",
            Self::Logs(_) => "logs",
            Self::Uninstall(_) => "uninstall",
            Self::PathPrompt(_) => "path-prompt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ActivePluginExperienceState {
    Declarative {
        plugin_id: String,
        plugin_name: String,
        experience_id: String,
        title: String,
        schema_json: Value,
        last_result: Option<String>,
        error: Option<String>,
    },
    ExtensionPage {
        plugin_id: String,
        plugin_name: String,
        contribution_id: String,
        title: String,
        description: Option<String>,
        command: Option<String>,
        output_text: String,
        error: Option<String>,
    },
    HtmlBridge {
        plugin_id: String,
        plugin_name: String,
        experience_id: String,
        title: String,
        entry_path: String,
        bridge_version: u32,
        permissions: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HtmlBridgeSessionStatus {
    #[default]
    Idle,
    Connecting,
    Connected {
        bridge_version: u32,
        tone: String,
    },
    Error(String),
    Unavailable(String),
}

static HTML_BRIDGE_STATUS_STORE: LazyLock<
    RwLock<BTreeMap<(String, String), HtmlBridgeSessionStatus>>,
> = LazyLock::new(|| RwLock::new(BTreeMap::new()));

static HTML_BRIDGE_ACTION_QUEUE: LazyLock<RwLock<BTreeMap<(String, String), String>>> =
    LazyLock::new(|| RwLock::new(BTreeMap::new()));

pub fn set_html_bridge_status(
    plugin_id: &str,
    experience_id: &str,
    status: HtmlBridgeSessionStatus,
) {
    if let Ok(mut guard) = HTML_BRIDGE_STATUS_STORE.write() {
        guard.insert((plugin_id.to_string(), experience_id.to_string()), status);
    }
}

pub fn get_html_bridge_status(plugin_id: &str, experience_id: &str) -> HtmlBridgeSessionStatus {
    HTML_BRIDGE_STATUS_STORE
        .read()
        .ok()
        .and_then(|g| g.get(&(plugin_id.to_string(), experience_id.to_string())).cloned())
        .unwrap_or_default()
}

pub fn clear_html_bridge_status(plugin_id: &str, experience_id: &str) {
    if let Ok(mut guard) = HTML_BRIDGE_STATUS_STORE.write() {
        guard.remove(&(plugin_id.to_string(), experience_id.to_string()));
    }
    if let Ok(mut guard) = HTML_BRIDGE_ACTION_QUEUE.write() {
        guard.remove(&(plugin_id.to_string(), experience_id.to_string()));
    }
}

pub fn request_html_bridge_action(plugin_id: &str, experience_id: &str, action: &str) {
    if let Ok(mut guard) = HTML_BRIDGE_ACTION_QUEUE.write() {
        guard.insert(
            (plugin_id.to_string(), experience_id.to_string()),
            action.to_string(),
        );
    }
}

pub fn take_html_bridge_action(plugin_id: &str, experience_id: &str) -> Option<String> {
    HTML_BRIDGE_ACTION_QUEUE
        .write()
        .ok()
        .and_then(|mut g| g.remove(&(plugin_id.to_string(), experience_id.to_string())))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceConsoleEntry {
    pub timestamp: String,
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceConsoleState {
    pub open: bool,
    pub target_plugin_id: Option<String>,
    pub target_label: String,
    pub command_input: String,
    pub entries: Vec<ExperienceConsoleEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginOverlayState {
    pub active_modal: Option<PluginModalState>,
    pub active_experience: Option<ActivePluginExperienceState>,
    pub console: ExperienceConsoleState,
    pub visible_market_limit: usize,
    pub plugin_meta: BTreeMap<String, PluginCardExtras>,
    pub notice: Option<String>,
}

impl Default for PluginOverlayState {
    fn default() -> Self {
        Self {
            active_modal: None,
            active_experience: None,
            console: ExperienceConsoleState::default(),
            visible_market_limit: DEFAULT_VISIBLE_MARKET_PLUGINS,
            plugin_meta: BTreeMap::new(),
            notice: None,
        }
    }
}

pub(super) fn record_plugin_audit(id: impl Into<String>, el: impl IntoElement) -> Div {
    let audit_id = id.into();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
        })
        .child(el)
}

fn plugin_modal_frame(
    audit_id: &str,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    wide: bool,
    error: Option<String>,
    notice: Option<String>,
    body: Div,
    footer_left: Option<AnyElement>,
    footer_right: Vec<AnyElement>,
    on_close_actions: &PluginActions,
    pal: &HubPalette,
) -> AnyElement {
    let b_bg = on_close_actions.clone();
    let scroll_audit = format!("{audit_id}-body-scroll");
    let card = div()
        .on_children_prepainted(move |bounds, _, cx| {
            // The scroll viewport is the penultimate direct child (before the footer).
            // Observing it here preserves its flex sizing; an extra wrapper can leave
            // a percentage-height child unconstrained and cover the fixed footer.
            if let Some(bounds) = bounds.len().checked_sub(2).and_then(|i| bounds.get(i)) {
                twilight_ui::audit::record(scroll_audit.clone(), vec![*bounds], cx);
            }
        })
        .id(SharedString::from(audit_id.to_string()))
        .w(px(if wide { 640.0 } else { 520.0 }))
        .max_w_full()
        .max_h(px(580.0))
        .overflow_hidden()
        .p(px(20.0))
        .rounded(px(20.0))
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.primary_line)
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg_muted)
                        .child(subtitle.into()),
                ),
        )
        .when_some(error, |c, err| {
            c.child(div().flex_shrink_0().child(hub_banner(err, true, pal)))
        })
        .when_some(notice, |c, msg| {
            c.child(div().flex_shrink_0().child(hub_banner(msg, false, pal)))
        })
        .child(
            div()
                .id(SharedString::from(format!("{audit_id}-body-scroll")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
        .child(
            div()
                .flex_shrink_0()
                .pt(px(10.0))
                .border_t_1()
                .border_color(pal.card_border)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .children(footer_left),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .children(footer_right),
                ),
        );

    div()
        .id("plugin-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(rgba(0x020617b8))
        .flex()
        .items_center()
        .justify_center()
        .pt(px(24.0))
        .px(px(24.0))
        .pb(px(120.0))
        .on_click(move |_, _, _| b_bg.emit(&PluginAction::ClosePluginModal))
        .child(record_plugin_audit(audit_id, card))
        .into_any_element()
}

/// Renders active plugin experience/extension page overlay, console overlay, and any open modal
/// on top of `PluginPageView`.
pub(super) fn render_plugin_overlays(
    overlay: &PluginOverlayState,
    actions: &PluginActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> Vec<AnyElement> {
    let locale = ActiveLocaleState::current(cx);
    let mut layers = Vec::new();
    if let Some(exp) = &overlay.active_experience
        && !matches!(exp,ActivePluginExperienceState::HtmlBridge{..}) {
        layers.push(render_experience_overlay(
            exp,
            &overlay.console,
            actions,
            locale,
            window,
            cx,
            pal,
        ));
    }
    if let Some(modal) = &overlay.active_modal {
        layers.push(match modal {
            PluginModalState::InstallConfirm(st) => {
                render_install_confirm_modal(st, actions, locale, pal)
            }
            PluginModalState::Settings(st) => {
                render_settings_modal(st, actions, locale, window, cx, pal)
            }
            PluginModalState::Logs(st) => render_logs_modal(st, actions, locale, pal),
            PluginModalState::Uninstall(st) => render_uninstall_modal(st, actions, locale, pal),
            PluginModalState::PathPrompt(st) => {
                render_path_prompt_modal(st, actions, locale, window, cx, pal)
            }
        });
    }
    layers
}

fn render_install_confirm_modal(
    st: &PluginInstallConfirmState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let source_label = match st.source_kind.as_str() {
        "market" => l(
            locale,
            "发现市场（签名校验）",
            "Discover Market (Signature Verified)",
        ),
        "directory" => l(
            locale,
            "本地未打包开发目录",
            "Local Unpacked Dev Directory",
        ),
        _ => l(locale, "本地 .tep 安装包", "Local .tep Package"),
    };
    let sig_tone = if st.official || st.signature_status == "valid" {
        HubBadgeTone::Success
    } else if st.signature_status == "dev-directory" {
        HubBadgeTone::Info
    } else {
        HubBadgeTone::Warning
    };
    let fp_text = st
        .key_fingerprint_sha256
        .as_deref()
        .map(|s| s.chars().take(20).collect::<String>())
        .unwrap_or_else(|| l(locale, "无签名指纹", "No signature fingerprint").into());

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(st.name.clone()),
                        )
                        .child(hub_badge(
                            format!("v{}", st.version),
                            HubBadgeTone::Neutral,
                            pal,
                        ))
                        .child(hub_badge(source_label, HubBadgeTone::Accent, pal))
                        .child(hub_badge(
                            format!(
                                "{}{}{}",
                                l(locale, "签名：", "Signature: "),
                                st.signature_status,
                                st.publisher
                                    .as_deref()
                                    .map(|p| format!(" · {p}"))
                                    .unwrap_or_default()
                            ),
                            sig_tone,
                            pal,
                        )),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!("Plugin ID: {} · Author: {}", st.plugin_id, st.author)
                        } else {
                            format!("插件 ID：{} · 作者：{}", st.plugin_id, st.author)
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg)
                        .child(st.description.clone()),
                ),
        )
        .child(
            div()
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "完整性与来源证据", "Integrity & Provenance")),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(format!(
                            "{}{}",
                            l(locale, "来源路径/地址：", "Source Path/URL: "),
                            st.source_location
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(format!(
                            "SHA-256{}{}",
                            l(locale, "：", ": "),
                            st.sha256.as_deref().unwrap_or(l(
                                locale,
                                "开发目录（安装时逐文件校验）",
                                "Dev directory (verified per file on install)"
                            ))
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(format!(
                            "{}{fp_text}",
                            l(locale, "发布者公钥指纹：", "Publisher Public Key Fingerprint: ")
                        )),
                )
                .when_some(st.already_installed_version.clone(), |d, prev| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.primary)
                            .child(if locale.is_en() {
                                format!("Overwrite/upgrade installed version: v{prev} → v{}", st.version)
                            } else {
                                format!("覆盖/升级已安装版本：v{prev} → v{}", st.version)
                            }),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(if locale.is_en() {
                            format!("Requested Permissions ({})", st.permissions.len())
                        } else {
                            format!("请求的权限（{} 项）", st.permissions.len())
                        }),
                )
                .child(if st.permissions.is_empty() {
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(l(
                            locale,
                            "此扩展未声明敏感宿主权限",
                            "This extension declares no sensitive host permissions",
                        ))
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(st.permissions.iter().map(|perm| {
                            hub_badge(perm.clone(), HubBadgeTone::Info, pal)
                        }))
                        .into_any_element()
                }),
        );

    if let Some(compat) = &st.compatibility_note {
        body = body.child(hub_banner(compat.clone(), false, pal));
    }
    for warn in &st.risk_warnings {
        body = body.child(hub_banner(warn.clone(), st.built_in_blocked, pal));
    }

    let b_cancel = actions.clone();
    let b_confirm = actions.clone();
    let cancel_btn = record_plugin_audit(
        "plug-modal-cancel",
        BohrButton::new("plug-modal-cancel-btn", l(locale, "取消", "Cancel"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Ghost)
            .disabled(st.busy)
            .on_click(move |_, _, _| b_cancel.emit(&PluginAction::ClosePluginModal)),
    )
    .into_any_element();

    let confirm_label = if st.busy {
        l(locale, "正在安装…", "Installing…")
    } else if st.already_installed_version.is_some() {
        l(locale, "确认更新并启用", "Confirm Update & Enable")
    } else {
        l(locale, "信任并安装", "Trust & Install")
    };
    let confirm_btn = record_plugin_audit(
        "plug-modal-install-confirm",
        BohrButton::new("plug-modal-install-confirm-btn", confirm_label)
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Primary)
            .disabled(st.busy || st.built_in_blocked)
            .on_click(move |_, _, _| b_confirm.emit(&PluginAction::ConfirmInstallPreview)),
    )
    .into_any_element();

    plugin_modal_frame(
        "plug-modal-install-confirm-card",
        l(locale, "确认安装扩展", "Confirm Extension Install"),
        l(
            locale,
            "安装前请核对来源、SHA-256 摘要、Ed25519 签名与权限清单",
            "Verify source, SHA-256 digest, Ed25519 signature, and permissions before installing",
        ),
        true,
        st.error.clone(),
        None,
        body,
        Some(
            div()
                .text_size(px(11.5))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "扩展将在受限 QuickJS 沙箱中运行",
                    "Extension runs in a restricted QuickJS sandbox",
                ))
                .into_any_element(),
        ),
        vec![cancel_btn, confirm_btn],
        actions,
        pal,
    )
}

fn render_settings_modal(
    st: &PluginSettingsModalState,
    actions: &PluginActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let fields=st.form.as_ref().map(|f|&f.fields).unwrap_or(&st.fields);
    let values=st.form.as_ref().map(|f|&f.values).unwrap_or(&st.values);
    let mut body=div().flex().flex_col().gap(px(12.));
    if let Some(notice)=st.form.as_ref().and_then(|f|f.notice.clone()){
        body=body.child(div().text_size(px(13.)).line_height(px(20.)).text_color(pal.fg).child(notice));
    }
    if fields.is_empty() && st.panel_commands.is_empty() {
        body = body.child(
            div()
                .py(px(24.0))
                .text_center()
                .text_size(px(13.0))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "该扩展未声明可配置参数（contributes.settings 为空）。",
                    "This extension declares no configurable settings (contributes.settings is empty).",
                )),
        );
    } else {
        let mut previous_group=None;
        for (idx, field) in fields.iter().enumerate() {
            let group=st.form.as_ref().and_then(|f|f.groups.get(&field.key));
            if previous_group!=group {
                if let Some(title)=group {
                    body=body.child(div().mt(px(8.)).text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(pal.fg).child(title.clone()));
                }
                previous_group=group;
            }
            let current_val = values
                .get(&field.key)
                .or(field.default_value.as_ref());
            let key_clone = field.key.clone();
            let bus = actions.clone();

            let control_el: AnyElement = match field.field_type.as_str() {
                "button" => {
                    let plugin_id=st.plugin_id.clone();
                    record_plugin_audit(format!("plug-set-action-{}",field.key),
                        BohrButton::new(format!("plug-set-action-btn-{idx}"),field.title.clone()).size(BohrButtonSize::Sm)
                            .disabled(st.saving).on_click(move|_,_,_|bus.emit(&PluginAction::RunSettingsFormAction{plugin_id:plugin_id.clone(),key:key_clone.clone()})),
                    ).into_any_element()
                }
                "boolean" => {
                    let checked = current_val.and_then(Value::as_bool).unwrap_or(false);
                    record_plugin_audit(
                        format!("plug-set-field-{}", field.key),
                        BohrSwitch::new(format!("plug-set-sw-{idx}"), checked).on_toggle(
                            move |next, _, _| {
                                bus.emit(&PluginAction::UpdateSettingField {
                                    key: key_clone.clone(),
                                    value_json: serde_json::json!(next).to_string(),
                                });
                            },
                        ),
                    )
                    .into_any_element()
                }
                "select" => {
                    let selected = current_val
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(field.options.iter().enumerate().map(|(oi, opt)| {
                            let is_active = selected == opt.value;
                            let val_s = opt.value.clone();
                            let k = field.key.clone();
                            let b = actions.clone();
                            record_plugin_audit(
                                format!("plug-set-opt-{}-{oi}", field.key),
                                BohrButton::new(
                                    format!("plug-set-opt-btn-{idx}-{oi}"),
                                    opt.label.clone(),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(if is_active {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Secondary
                                })
                                .on_click(move |_, _, _| {
                                    b.emit(&PluginAction::UpdateSettingField {
                                        key: k.clone(),
                                        value_json: serde_json::json!(val_s).to_string(),
                                    });
                                }),
                            )
                        }))
                        .into_any_element()
                }
                "secret" => {
                    let text_val = current_val
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let focus = make_focus_handle(&format!("plug-set-in-{idx}"), window, cx);
                    record_plugin_audit(
                        format!("plug-set-field-{}", field.key),
                        render_secret_input(
                            format!("plug-set-secret-{idx}"),
                            text_val,
                            field
                                .placeholder
                                .clone()
                                .unwrap_or_else(|| {
                                    l(
                                        locale,
                                        "密钥值（将使用 DPAPI 加密存储）",
                                        "Secret value (encrypted with DPAPI)",
                                    )
                                    .into()
                                }),
                            st.saving,
                            focus,
                            pal,
                            window,
                            move |v, win, _| {
                                bus.emit(&PluginAction::UpdateSettingField {
                                    key: key_clone.clone(),
                                    value_json: serde_json::json!(v).to_string(),
                                });
                                win.refresh();
                            },
                            None,
                        ),
                    )
                    .into_any_element()
                }
                "number" => {
                    let text_val = current_val
                        .and_then(|v| {
                            v.as_f64()
                                .map(|n| n.to_string())
                                .or_else(|| v.as_str().map(ToString::to_string))
                        })
                        .unwrap_or_default();
                    let focus = make_focus_handle(&format!("plug-set-in-{idx}"), window, cx);
                    record_plugin_audit(
                        format!("plug-set-field-{}", field.key),
                        BohrInput::new(format!("plug-set-num-{idx}"), text_val)
                            .placeholder(
                                field
                                    .placeholder
                                    .clone()
                                    .unwrap_or_else(|| l(locale, "请输入数值", "Enter a number").into()),
                            )
                            .disabled(st.saving)
                            .track_focus(focus)
                            .on_change(move |v, win, _| {
                                let json_v = v
                                    .trim()
                                    .parse::<f64>()
                                    .map(|n| serde_json::json!(n))
                                    .unwrap_or_else(|_| serde_json::json!(v));
                                bus.emit(&PluginAction::UpdateSettingField {
                                    key: key_clone.clone(),
                                    value_json: json_v.to_string(),
                                });
                                win.refresh();
                            }),
                    )
                    .into_any_element()
                }
                _ => {
                    let text_val = current_val
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let focus = make_focus_handle(&format!("plug-set-in-{idx}"), window, cx);
                    record_plugin_audit(
                        format!("plug-set-field-{}", field.key),
                        BohrInput::new(format!("plug-set-txt-{idx}"), text_val)
                            .placeholder(
                                field
                                    .placeholder
                                    .clone()
                                    .unwrap_or_else(|| l(locale, "请输入配置项", "Enter setting value").into()),
                            )
                            .disabled(st.saving)
                            .track_focus(focus)
                            .on_change(move |v, win, _| {
                                bus.emit(&PluginAction::UpdateSettingField {
                                    key: key_clone.clone(),
                                    value_json: serde_json::json!(v).to_string(),
                                });
                                win.refresh();
                            }),
                    )
                    .into_any_element()
                }
            };

            body = body.child(
                div()
                    .p(px(12.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(field.title.clone()),
                            )
                            .when(st.form.is_none(),|d|d.child(hub_badge(field.key.clone(), HubBadgeTone::Neutral, pal))),
                    )
                    .when_some(field.description.clone(), |d, desc| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(desc),
                        )
                    })
                    .child(control_el),
            );
        }

        for (pi, panel) in st.panel_commands.iter().filter(|_|st.form.is_none()).enumerate() {
            let mut row = div().flex().flex_wrap().gap(px(8.0));
            if let Some(sub_cmd)=panel.open_command.clone().or_else(||panel.submit_command.clone()) {
                let pid = st.plugin_id.clone();
                let bus = actions.clone();
                row = row.child(record_plugin_audit(
                    format!("plug-panel-submit-{pi}"),
                    BohrButton::new(
                        format!("plug-panel-sub-btn-{pi}"),
                        if panel.open_command.is_some() {
                            l(locale, "打开设置", "Open Settings")
                        } else {
                            l(locale, "提交", "Submit")
                        },
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Soft)
                        .on_click(move |_, _, _| {
                            bus.emit(&PluginAction::RunSettingsPanelCommand {
                                plugin_id: pid.clone(),
                                command: sub_cmd.clone(),
                            });
                        }),
                ));
            }
            if let Some(rst_cmd) = panel.reset_command.clone() {
                let pid = st.plugin_id.clone();
                let bus = actions.clone();
                row = row.child(record_plugin_audit(
                    format!("plug-panel-reset-{pi}"),
                    BohrButton::new(
                        format!("plug-panel-rst-btn-{pi}"),
                        l(locale, "执行面板重置命令", "Run Panel Reset Command"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, _, _| {
                            bus.emit(&PluginAction::RunSettingsPanelCommand {
                                plugin_id: pid.clone(),
                                command: rst_cmd.clone(),
                            });
                        }),
                ));
            }
            body = body.child(
                div()
                    .p(px(12.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(format!(
                                "{}{}",
                                l(locale, "设置面板动作：", "Settings Panel Action: "),
                                panel.title
                            )),
                    )
                    .when_some(panel.description.clone(), |d, desc| {
                        d.child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(desc))
                    })
                    .child(row),
            );
        }
    }

    let b_reset = actions.clone();
    let b_close = actions.clone();
    let b_save = actions.clone();

    let reset_btn = record_plugin_audit(
        "plug-settings-reset",
        BohrButton::new("plug-settings-reset-btn", l(locale, "恢复默认", "Reset Defaults"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Ghost)
            .disabled(st.saving || fields.is_empty() || st.form.as_ref().is_some_and(|f|f.clear.is_none()))
            .on_click(move |_, _, _| b_reset.emit(&PluginAction::ResetPluginSettings)),
    )
    .into_any_element();

    let close_btn = record_plugin_audit(
        "plug-modal-close",
        BohrButton::new("plug-settings-close-btn", l(locale, "关闭", "Close"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Secondary)
            .on_click(move |_, _, _| b_close.emit(&PluginAction::ClosePluginModal)),
    )
    .into_any_element();

    let save_btn = record_plugin_audit(
        "plug-settings-save",
        BohrButton::new(
            "plug-settings-save-btn",
            if st.saving {
                l(locale, "保存中…", "Saving…")
            } else {
                l(locale, "保存设置", "Save Settings")
            },
        )
        .size(BohrButtonSize::Sm)
        .variant(BohrButtonVariant::Primary)
        .disabled(st.saving || fields.is_empty())
        .on_click(move |_, _, _| b_save.emit(&PluginAction::SavePluginSettings)),
    )
    .into_any_element();

    plugin_modal_frame(
        "plug-modal-settings-card",
        format!(
            "{} · {}",
            l(locale, "扩展设置", "Extension Settings"),
            st.plugin_name
        ),
        if st.form.is_some() {
            String::new()
        } else if locale.is_en() {
            format!(
                "Plugin ID: {} · Secret fields automatically persist with Windows DPAPI encryption",
                st.plugin_id
            )
        } else {
            format!(
                "插件 ID：{} · 密钥字段自动使用 Windows DPAPI 加密持久化",
                st.plugin_id
            )
        },
        true,
        st.error.clone(),
        st.notice.clone(),
        body,
        (st.form.as_ref().is_none_or(|form|form.clear.is_some())).then_some(reset_btn),
        vec![close_btn, save_btn],
        actions,
        pal,
    )
}

fn render_logs_modal(
    st: &PluginLogsModalState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(pal.radius_sm)
                .bg(pal.subtle_bg)
                .text_size(px(11.5))
                .text_color(pal.fg_muted)
                .child(format!("{}{}", l(locale, "日志文件：", "Log file: "), st.log_path)),
        )
        .child(
            div()
                .id("plug-logs-monospace-box")
                .p(px(12.0))
                .min_h(px(220.0))
                .rounded(pal.radius_md)
                .bg(rgb(0x0b1020))
                .border_1()
                .border_color(pal.card_border)
                .text_size(px(11.5))
                .text_color(rgb(0xe2e8f0))
                .child(if st.content.trim().is_empty() {
                    l(
                        locale,
                        "暂无日志输出。插件激活或调用 logger.{debug,info,warn,error} 后将自动写入轮转日志文件。",
                        "No log output yet. Entries are written automatically to the rotating log file after plugin activation or logger.{debug,info,warn,error} calls.",
                    )
                    .to_string()
                } else {
                    st.content.clone()
                }),
        );

    let pid_ref = st.plugin_id.clone();
    let pid_clr = st.plugin_id.clone();
    let path_copy = st.log_path.clone();
    let b_ref = actions.clone();
    let b_clr = actions.clone();
    let b_copy = actions.clone();
    let b_close = actions.clone();

    let left_actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .child(record_plugin_audit(
            "plug-logs-refresh",
            BohrButton::new("plug-logs-refresh-btn", l(locale, "刷新", "Refresh"))
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .disabled(st.loading)
                .on_click(move |_, _, _| {
                    b_ref.emit(&PluginAction::RefreshPluginLogs(pid_ref.clone()));
                }),
        ))
        .child(record_plugin_audit(
            "plug-logs-clear",
            BohrButton::new("plug-logs-clear-btn", l(locale, "清空日志", "Clear Logs"))
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Ghost)
                .disabled(st.loading)
                .on_click(move |_, _, _| {
                    b_clr.emit(&PluginAction::ClearPluginLogs(pid_clr.clone()));
                }),
        ))
        .child(record_plugin_audit(
            "plug-logs-copy",
            BohrButton::new("plug-logs-copy-btn", l(locale, "复制路径", "Copy Path"))
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Ghost)
                .on_click(move |_, _, _| {
                    b_copy.emit(&PluginAction::CopyPluginLogPath(path_copy.clone()));
                }),
        ))
        .into_any_element();

    let close_btn = record_plugin_audit(
        "plug-modal-close",
        BohrButton::new("plug-logs-close-btn", l(locale, "关闭", "Close"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Primary)
            .on_click(move |_, _, _| b_close.emit(&PluginAction::ClosePluginModal)),
    )
    .into_any_element();

    plugin_modal_frame(
        "plug-modal-logs-card",
        format!("{} · {}", l(locale, "运行日志", "Runtime Logs"), st.plugin_name),
        l(
            locale,
            "展示最近 20 KiB 持久化日志尾部（超过 1 MiB 自动轮转至 .log.1）",
            "Showing trailing 20 KiB of persisted logs (rotates to .log.1 above 1 MiB)",
        ),
        true,
        st.error.clone(),
        st.notice.clone(),
        body,
        Some(left_actions),
        vec![close_btn],
        actions,
        pal,
    )
}

fn render_uninstall_modal(
    st: &PluginUninstallModalState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let b_toggle = actions.clone();
    let b_cancel = actions.clone();
    let b_confirm = actions.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(14.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(format!("{} (v{})", st.plugin_name, st.version)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(format!("{}{}", l(locale, "插件 ID：", "Plugin ID: "), st.plugin_id)),
                ),
        )
        .when(st.built_in, |d| {
            d.child(hub_banner(
                l(
                    locale,
                    "自带插件不能卸载；如需关闭，请在已安装列表中停用开关。",
                    "Built-in plugins cannot be uninstalled; toggle them off in the installed list instead.",
                ),
                true,
                pal,
            ))
        })
        .when(!st.built_in, |d| {
            d.child(
                div()
                    .p(px(12.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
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
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(l(
                                        locale,
                                        "同时删除插件私有数据 (plugin-data)",
                                        "Also remove private plugin data (plugin-data)",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(l(
                                        locale,
                                        "清理该插件的独立配置、加密密钥、存储及日志文件",
                                        "Clear isolated settings, encrypted secrets, storage, and log files",
                                    )),
                            ),
                    )
                    .child(record_plugin_audit(
                        "plug-uninstall-remove-data",
                        BohrSwitch::new("plug-uninstall-remove-data-sw", st.remove_data)
                            .on_toggle(move |next, _, _| {
                                b_toggle.emit(&PluginAction::ToggleUninstallRemoveData(next));
                            }),
                    )),
            )
        });

    let cancel_btn = record_plugin_audit(
        "plug-modal-cancel",
        BohrButton::new("plug-uninstall-cancel-btn", l(locale, "取消", "Cancel"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Ghost)
            .disabled(st.busy)
            .on_click(move |_, _, _| b_cancel.emit(&PluginAction::ClosePluginModal)),
    )
    .into_any_element();

    let confirm_btn = record_plugin_audit(
        "plug-uninstall-confirm",
        BohrButton::new(
            "plug-uninstall-confirm-btn",
            if st.busy {
                l(locale, "卸载中…", "Uninstalling…")
            } else {
                l(locale, "确认卸载", "Uninstall")
            },
        )
        .size(BohrButtonSize::Sm)
        .variant(BohrButtonVariant::Danger)
        .disabled(st.busy || st.built_in)
        .on_click(move |_, _, _| b_confirm.emit(&PluginAction::ConfirmUninstallPlugin)),
    )
    .into_any_element();

    plugin_modal_frame(
        "plug-modal-uninstall-card",
        l(locale, "卸载扩展", "Uninstall Extension"),
        l(
            locale,
            "将先安全停用插件运行时并调用 deactivate()，随后移除插件目录",
            "Safely deactivates runtime and calls deactivate() before removing the plugin directory",
        ),
        false,
        st.error.clone(),
        None,
        body,
        None,
        vec![cancel_btn, confirm_btn],
        actions,
        pal,
    )
}

fn render_path_prompt_modal(
    st: &PluginPathPromptState,
    actions: &PluginActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let is_dir = st.kind == "directory";
    let focus = make_focus_handle("plug-path-prompt-in", window, cx);
    let b_in = actions.clone();
    let b_browse = actions.clone();
    let b_cancel = actions.clone();
    let b_submit = actions.clone();
    let kind_browse = st.kind.clone();
    let kind_submit = st.kind.clone();
    let path_submit = st.path_input.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(pal.fg_muted)
                .child(if is_dir {
                    l(
                        locale,
                        "请选择或输入包含 plugin.json 的未打包开发插件文件夹路径：",
                        "Choose or enter the path to an unpacked dev plugin folder containing plugin.json:",
                    )
                } else {
                    l(
                        locale,
                        "请选择或输入本地 .tep 扩展安装包文件路径：",
                        "Choose or enter the path to a local .tep extension package file:",
                    )
                }),
        )
        .child(record_plugin_audit(
            "plug-path-input",
            BohrInput::new("plug-path-prompt-input", st.path_input.clone())
                .placeholder(if is_dir {
                    l(
                        locale,
                        "例如：D:\\my-plugins\\demo-plugin",
                        "e.g. D:\\my-plugins\\demo-plugin",
                    )
                } else {
                    l(
                        locale,
                        "例如：D:\\downloads\\my-plugin-1.0.0.tep",
                        "e.g. D:\\downloads\\my-plugin-1.0.0.tep",
                    )
                })
                .disabled(st.busy)
                .track_focus(focus)
                .on_change(move |v, win, _| {
                    b_in.emit(&PluginAction::UpdateInstallPathInput(v));
                    win.refresh();
                }),
        ))
        .child(
            div().flex().flex_row().gap(px(8.0)).child(record_plugin_audit(
                "plug-path-browse",
                BohrButton::new(
                    "plug-path-browse-btn",
                    if is_dir {
                        l(locale, "浏览文件夹…", "Browse Folder…")
                    } else {
                        l(locale, "浏览 .tep 文件…", "Browse .tep File…")
                    },
                )
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .disabled(st.busy)
                .on_click(move |_, _, _| {
                    b_browse.emit(&PluginAction::BrowseInstallPathNative(kind_browse.clone()));
                }),
            )),
        );

    let cancel_btn = record_plugin_audit(
        "plug-modal-cancel",
        BohrButton::new("plug-path-cancel-btn", l(locale, "取消", "Cancel"))
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Ghost)
            .on_click(move |_, _, _| b_cancel.emit(&PluginAction::ClosePluginModal)),
    )
    .into_any_element();

    let submit_btn = record_plugin_audit(
        "plug-path-submit",
        BohrButton::new(
            "plug-path-submit-btn",
            l(locale, "解析并预览", "Inspect & Preview"),
        )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Primary)
            .disabled(st.busy || st.path_input.trim().is_empty())
            .on_click(move |_, _, _| {
                b_submit.emit(&PluginAction::SubmitInstallPath {
                    kind: kind_submit.clone(),
                    path: path_submit.clone(),
                });
            }),
    )
    .into_any_element();

    plugin_modal_frame(
        "plug-modal-path-prompt-card",
        if is_dir {
            l(locale, "加载开发插件目录", "Load Dev Plugin Directory")
        } else {
            l(
                locale,
                "从本地安装包 (.tep) 安装",
                "Install from Local Package (.tep)",
            )
        },
        l(
            locale,
            "解析清单与 SHA-256 摘要后将展示信任与权限确认页",
            "Shows trust & permission confirmation after parsing manifest and SHA-256 digest",
        ),
        false,
        st.error.clone(),
        None,
        body,
        None,
        vec![cancel_btn, submit_btn],
        actions,
        pal,
    )
}

fn render_experience_overlay(
    exp: &ActivePluginExperienceState,
    console: &ExperienceConsoleState,
    actions: &PluginActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let b_close = actions.clone();
    let b_console = actions.clone();
    let b_bg = actions.clone();

    let (title, subtitle, body_el): (String, String, AnyElement) = match exp {
        ActivePluginExperienceState::Declarative {
            plugin_id,
            plugin_name,
            experience_id,
            title,
            schema_json,
            last_result,
            error,
        } => {
            let pid = plugin_id.clone();
            let eid = experience_id.clone();
            let bus = actions.clone();
            let ui_actions = ExperienceUiActions::with_handler(move |ev: &ExperienceUiEvent| {
                let (action_id, bind_key, value_json) = match ev {
                    ExperienceUiEvent::Action { action_id, payload } => (
                        action_id.clone(),
                        None,
                        payload.as_ref().map(|v| v.to_string()),
                    ),
                    ExperienceUiEvent::StateChange {
                        bind_key,
                        value,
                        action_id,
                    } => (
                        action_id
                            .clone()
                            .unwrap_or_else(|| format!("state:{bind_key}")),
                        Some(bind_key.clone()),
                        Some(value.to_string()),
                    ),
                };
                bus.emit(&PluginAction::DispatchExperienceAction {
                    plugin_id: pid.clone(),
                    experience_id: eid.clone(),
                    action_id,
                    bind_key,
                    value_json,
                });
            });
            let renderer = DeclarativeExperienceRenderer::from_json(
                plugin_id.clone(),
                schema_json,
                ui_actions,
            );
            let el = div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .when_some(error.clone(), |d, e| d.child(hub_banner(e, true, pal)))
                .when_some(last_result.clone(), |d, r| d.child(hub_banner(r, false, pal)))
                .child(renderer)
                .into_any_element();
            (
                title.clone(),
                if locale.is_en() {
                    format!("{plugin_name} · Declarative Native Experience ({experience_id})")
                } else {
                    format!("{plugin_name} · 声明式原生体验 ({experience_id})")
                },
                el,
            )
        }
        ActivePluginExperienceState::ExtensionPage {
            plugin_id,
            plugin_name,
            title,
            description,
            command,
            output_text,
            error,
            ..
        } => {
            let b_ref = actions.clone();
            let b_empty = actions.clone();
            let has_output = !output_text.trim().is_empty();
            let has_command = command.as_deref().is_some_and(|c| !c.trim().is_empty());
            let action_label = if has_output {
                l(locale, "重新执行命令", "Re-run Command")
            } else {
                l(locale, "执行", "Run")
            };
            let el = div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .when_some(description.clone(), |d, desc| {
                    d.child(div().text_size(px(12.5)).text_color(pal.fg_muted).child(desc))
                })
                .when_some(error.clone(), |d, e| d.child(hub_banner(e, true, pal)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(format!(
                                    "{}{}",
                                    l(
                                        locale,
                                        "安全数据渲染（禁止执行原始 HTML）· 命令：",
                                        "Safe data view (raw HTML disabled) · Command: "
                                    ),
                                    command.as_deref().unwrap_or(l(locale, "无", "None"))
                                )),
                        )
                        .when(has_command, |row| {
                            row.child(record_plugin_audit(
                                "plug-ext-refresh",
                                BohrButton::new("plug-ext-refresh-btn", action_label)
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| {
                                        b_ref.emit(&PluginAction::RefreshExtensionPage);
                                    }),
                            ))
                        }),
                )
                .child(if has_output {
                    div()
                        .id("plug-ext-output-scroll")
                        .p(px(12.0))
                        .min_h(px(180.0))
                        .max_h(px(340.0))
                        .overflow_y_scroll()
                        .rounded(pal.radius_md)
                        .bg(rgb(0x0b1020))
                        .border_1()
                        .border_color(pal.card_border)
                        .text_size(px(12.0))
                        .text_color(rgb(0xe2e8f0))
                        .child(output_text.clone())
                        .into_any_element()
                } else {
                    div()
                        .p(px(16.0))
                        .min_h(px(140.0))
                        .rounded(pal.radius_md)
                        .bg(pal.subtle_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg_muted)
                                .child(if error.is_some() {
                                    l(
                                        locale,
                                        "命令执行失败，请检查日志或重试",
                                        "Command failed. Check logs or retry.",
                                    )
                                } else {
                                    l(locale, "暂无扩展输出内容", "No extension output yet")
                                }),
                        )
                        .when(has_command, |card| {
                            card.child(
                                BohrButton::new("plug-ext-empty-run-btn", l(locale, "执行", "Run"))
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        b_empty.emit(&PluginAction::RefreshExtensionPage);
                                    }),
                            )
                        })
                        .into_any_element()
                })
                .into_any_element();
            (
                title.clone(),
                format!(
                    "{plugin_name} ({plugin_id}) · {}",
                    l(locale, "扩展页面", "Extension Page")
                ),
                el,
            )
        }
        ActivePluginExperienceState::HtmlBridge { plugin_name, title, .. } => (
            title.clone(),
            plugin_name.clone(),
            div().into_any_element(), // Mounted at the root so launch pages fill the main window.
        ),
    };

    let console_section = console.open.then(|| {
        render_experience_console_panel(
            console,
            {
                let b = actions.clone();
                move |v| b.emit(&PluginAction::UpdateConsoleInput(v))
            },
            {
                let b = actions.clone();
                move || b.emit(&PluginAction::RunExperienceConsoleCommand)
            },
            {
                let b = actions.clone();
                move || b.emit(&PluginAction::ClearExperienceConsole)
            },
            window,
            cx,
            pal,
        )
    });

    let card = div()
        .id("plug-experience-overlay-card")
        .w(px(760.0))
        .max_w_full()
        .max_h(px(600.0))
        .overflow_hidden()
        .p(px(20.0))
        .rounded(px(20.0))
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.primary_line)
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(record_plugin_audit(
                            "plug-exp-console-toggle",
                            BohrButton::new(
                                "plug-exp-console-toggle-btn",
                                if console.open {
                                    l(locale, "隐藏控制台", "Hide Console")
                                } else {
                                    l(locale, "体验控制台", "Experience Console")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Soft)
                            .on_click(move |_, _, _| {
                                b_console.emit(&PluginAction::ToggleExperienceConsole);
                            }),
                        ))
                        .child(record_plugin_audit(
                            "plug-exp-close",
                            BohrButton::new("plug-exp-close-btn", l(locale, "关闭", "Close"))
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    b_close.emit(&PluginAction::ClosePluginExperience);
                                }),
                        )),
                ),
        )
        .child(
            div()
                .id("plug-experience-body-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(body_el)
                .when_some(console_section, |d, el| d.child(el)),
        );

    div()
        .id("plug-experience-backdrop")
        .absolute()
        .inset_0()
        .bg(rgba(0x020617b8))
        .flex()
        .items_center()
        .justify_center()
        .pt(px(24.0))
        .px(px(24.0))
        .pb(px(120.0))
        .on_click(move |_, _, _| b_bg.emit(&PluginAction::ClosePluginExperience))
        .child(record_plugin_audit("plug-experience-overlay", card))
        .into_any_element()
}

/// Reusable interactive Experience Console panel mounted in both Declarative Experiences
/// and `RhineLabArchiveView`.
pub(super) fn render_experience_console_panel<FIn, FRun, FClr>(
    console: &ExperienceConsoleState,
    on_input: FIn,
    on_run: FRun,
    on_clear: FClr,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement
where
    FIn: Fn(String) + 'static,
    FRun: Fn() + 'static,
    FClr: Fn() + 'static,
{
    let locale = ActiveLocaleState::current(cx);
    let focus = make_focus_handle("plug-console-cmd-in", window, cx);
    let console_title = l(locale, "Experience Console", "Experience Console");
    let label = if console.target_label.is_empty() {
        console_title.to_string()
    } else {
        format!("{console_title} · {}", console.target_label)
    };
    div()
        .id("experience-console-panel")
        .p(px(12.0))
        .rounded(pal.radius_md)
        .bg(rgb(0x090d18))
        .border_1()
        .border_color(pal.primary_line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            ThemeIcon::new(ThemeIconSlot::NavigationPlugin)
                                .size(px(14.0))
                                .color(pal.primary),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xf8fafc))
                                .child(label),
                        ),
                )
                .child(record_plugin_audit(
                    "plug-console-clear",
                    BohrButton::new("plug-console-clear-btn", l(locale, "清空输出", "Clear Output"))
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, _, _| on_clear()),
                )),
        )
        .child(
            div()
                .id("plug-console-entries")
                .max_h(px(150.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(if console.entries.is_empty() {
                    vec![
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0x94a3b8))
                            .child(l(
                                locale,
                                "输入命令（例如 `status`、`inspect`、`commands` 或插件命令 ID）执行交互检查。",
                                "Enter a command (e.g., `status`, `inspect`, `commands`, or a plugin command ID) for interactive inspection.",
                            ))
                            .into_any_element(),
                    ]
                } else {
                    console
                        .entries
                        .iter()
                        .map(|entry| {
                            let col = match entry.level.as_str() {
                                "error" => rgb(0xf87171),
                                "warn" => rgb(0xfbbf24),
                                "ok" => rgb(0x4ade80),
                                _ => rgb(0xe2e8f0),
                            };
                            div()
                                .text_size(px(11.5))
                                .text_color(col)
                                .child(format!(
                                    "[{}] [{}] {}",
                                    entry.timestamp, entry.source, entry.message
                                ))
                                .into_any_element()
                        })
                        .collect()
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div().flex_1().child(record_plugin_audit(
                        "plug-console-cmd-in",
                        BohrInput::new("plug-console-cmd-input", console.command_input.clone())
                            .placeholder(l(
                                locale,
                                "输入命令：status / inspect / <commandId> [jsonArgs]",
                                "Enter command: status / inspect / <commandId> [jsonArgs]",
                            ))
                            .track_focus(focus)
                            .on_change(move |v, win, _| {
                                on_input(v);
                                win.refresh();
                            }),
                    )),
                )
                .child(record_plugin_audit(
                    "plug-console-run",
                    BohrButton::new("plug-console-run-btn", l(locale, "执行", "Run"))
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .on_click(move |_, _, _| on_run()),
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod plugin_modals_tests {
    use super::*;

    #[test]
    fn default_plugin_overlay_state_has_expected_market_limit_and_no_modal() {
        let state = PluginOverlayState::default();
        assert_eq!(state.visible_market_limit, DEFAULT_VISIBLE_MARKET_PLUGINS);
        assert!(state.active_modal.is_none());
        assert!(state.active_experience.is_none());
        assert!(!state.console.open);
    }

    #[test]
    fn modal_state_kind_labels_cover_all_four_plugin_modals_and_path_prompt() {
        let confirm = PluginModalState::InstallConfirm(PluginInstallConfirmState {
            source_kind: "market".into(),
            source_location: "http://127.0.0.1/test.tep".into(),
            plugin_id: "com.example.demo".into(),
            name: "Demo".into(),
            version: "1.0.0".into(),
            author: "Tester".into(),
            description: "Desc".into(),
            sha256: Some("abc123".into()),
            signature_status: "valid".into(),
            publisher: Some("Trusted".into()),
            key_fingerprint_sha256: Some("deadbeef".into()),
            official: true,
            permissions: vec!["ui:inject".into()],
            risk_warnings: vec![],
            already_installed_version: None,
            built_in_blocked: false,
            compatibility_note: None,
            staged_path: None,
            busy: false,
            error: None,
        });
        assert_eq!(confirm.modal_kind_label(), "install-confirm");

        let settings = PluginModalState::Settings(PluginSettingsModalState {
            form:None,
            plugin_id: "com.example.demo".into(),
            plugin_name: "Demo".into(),
            fields: vec![],
            values: BTreeMap::new(),
            panel_commands: vec![],
            saving: false,
            notice: None,
            error: None,
        });
        assert_eq!(settings.modal_kind_label(), "settings");

        let logs = PluginModalState::Logs(PluginLogsModalState {
            plugin_id: "com.example.demo".into(),
            plugin_name: "Demo".into(),
            log_path: "logs/plugins/com.example.demo.log".into(),
            content: String::new(),
            loading: false,
            notice: None,
            error: None,
        });
        assert_eq!(logs.modal_kind_label(), "logs");

        let uninstall = PluginModalState::Uninstall(PluginUninstallModalState {
            plugin_id: "com.example.demo".into(),
            plugin_name: "Demo".into(),
            version: "1.0.0".into(),
            built_in: false,
            remove_data: true,
            busy: false,
            error: None,
        });
        assert_eq!(uninstall.modal_kind_label(), "uninstall");

        let prompt = PluginModalState::PathPrompt(PluginPathPromptState {
            kind: "tep".into(),
            path_input: String::new(),
            busy: false,
            error: None,
        });
        assert_eq!(prompt.modal_kind_label(), "path-prompt");
    }
}
