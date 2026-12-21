use super::*;

/// Interactive content state for [`DialogsViewModel::experience_flyout`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExperienceFlyoutContent {
    SdkBattery,
    PowerPulse,
    #[default]
    Static,
    Loading {
        plugin_id: String,
        #[serde(default)]
        experience_id: Option<String>,
    },
    Declarative {
        plugin_id: String,
        experience_id: String,
        schema_json: serde_json::Value,
        #[serde(default)]
        last_result: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    ExtensionCommand {
        plugin_id: String,
        contribution_id: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        command: Option<String>,
        output_text: String,
        #[serde(default)]
        error: Option<String>,
    },
    HtmlBridge {
        plugin_id: String,
        experience_id: String,
        entry_path: String,
        bridge_version: u32,
        #[serde(default)]
        permissions: Vec<String>,
    },
    Error {
        plugin_id: String,
        message: String,
    },
}

/// Interactive metadata & runtime binding for `ExperienceFlyout.vue` parity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceFlyoutState {
    #[serde(default)]
    pub plugin_id: String,
    #[serde(default)]
    pub button_id: Option<String>,
    #[serde(default)]
    pub experience_id: Option<String>,
    #[serde(default)]
    pub content: ExperienceFlyoutContent,
}

impl DialogsHostView {
    pub(super) fn render_experience_flyout(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let act_backdrop = self.actions.clone();
        let act_close = self.actions.clone();
        let act_esc = self.actions.clone();

        let flyout_focus = window
            .use_keyed_state("experience-flyout-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let first = window
            .use_keyed_state("experience-close-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let trap = flyout_focus.clone();
        let was_open = window.use_keyed_state("experience-flyout-was-open", cx, |_, _| false);
        if !*was_open.read(cx) {
            was_open.update(cx, |v, _| *v = true);
            window.focus(&first, cx);
        }

        let theme = ActiveThemeState::try_global(cx);
        let palette = theme
            .map(|t| t.palette.clone())
            .unwrap_or_else(|| ActiveThemeState::default().palette);
        let app_bg = theme
            .map(|t| t.palette.app_bg)
            .unwrap_or_else(|| rgb(0x141418).into());
        let header_fg = theme
            .map(|t| t.tokens.color("shell.control.text"))
            .unwrap_or(palette.fg);

        let vw = f32::from(window.viewport_size().width);
        let drawer_w = (vw * 0.94).min(420.0).max(260.0);

        let flyout_banner = |msg: String, is_err: bool| {
            let accent = if is_err {
                palette.danger
            } else {
                palette.primary
            };
            div()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .bg(accent.opacity(0.12))
                .border_1()
                .border_color(accent.opacity(0.32))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(if is_err { palette.danger } else { palette.fg })
                .child(msg)
        };

        let body_el: AnyElement = if let Some(view) = &self.experience_body {
            view.clone().into_any_element()
        } else {
            match &self.model.experience_flyout.content {
                ExperienceFlyoutContent::Static => div()
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .text_color(palette.fg_muted)
                    .child(self.model.experience_flyout_body.clone())
                    .into_any_element(),
                ExperienceFlyoutContent::Loading { plugin_id, .. } => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .py(px(24.0))
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.fg)
                            .child(l(
                                locale,
                                "正在连接扩展界面…",
                                "Connecting to extension view…",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.fg_muted)
                            .child(plugin_id.clone()),
                    )
                    .into_any_element(),
                ExperienceFlyoutContent::Declarative {
                    plugin_id,
                    experience_id,
                    schema_json,
                    last_result,
                    error,
                } => {
                    let act_ui = self.actions.clone();
                    let pid = plugin_id.clone();
                    let eid = experience_id.clone();
                    let ui_actions = ExperienceUiActions::with_handler(move |ev| match ev {
                        ExperienceUiEvent::Action { action_id, payload } => {
                            act_ui.dispatch(&DialogsAction::ExperienceFlyoutDispatch {
                                plugin_id: pid.clone(),
                                experience_id: eid.clone(),
                                action_id: action_id.clone(),
                                bind_key: None,
                                value_json: payload
                                    .as_ref()
                                    .and_then(|v| serde_json::to_string(v).ok()),
                            });
                        }
                        ExperienceUiEvent::StateChange {
                            bind_key,
                            value,
                            action_id,
                        } => {
                            act_ui.dispatch(&DialogsAction::ExperienceFlyoutDispatch {
                                plugin_id: pid.clone(),
                                experience_id: eid.clone(),
                                action_id: action_id
                                    .clone()
                                    .unwrap_or_else(|| format!("state:{bind_key}")),
                                bind_key: Some(bind_key.clone()),
                                value_json: serde_json::to_string(value).ok(),
                            });
                        }
                    });

                    let mut col = div().flex().flex_col().gap(px(12.0)).w_full();
                    if let Some(err) = error.as_ref().filter(|s| !s.trim().is_empty()) {
                        col = col.child(flyout_banner(err.clone(), true));
                    }
                    if let Some(res) = last_result.as_ref().filter(|s| !s.trim().is_empty()) {
                        col = col.child(flyout_banner(res.clone(), false));
                    }
                    col = col.child(DeclarativeExperienceRenderer::from_json(
                        plugin_id.clone(),
                        schema_json,
                        ui_actions,
                    ));
                    col.into_any_element()
                }
                ExperienceFlyoutContent::ExtensionCommand {
                    plugin_id,
                    contribution_id,
                    description,
                    command,
                    output_text,
                    error,
                } => {
                    let act_refresh = self.actions.clone();
                    let mut col = div().flex().flex_col().gap(px(10.0)).w_full().child(
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.fg_muted)
                            .child(format!("{plugin_id} · {contribution_id}")),
                    );
                    if let Some(desc) = description.as_ref().filter(|s| !s.trim().is_empty()) {
                        col = col.child(
                            div()
                                .text_size(px(13.0))
                                .line_height(px(20.0))
                                .text_color(palette.fg)
                                .child(desc.clone()),
                        );
                    }
                    if let Some(err) = error.as_ref().filter(|s| !s.trim().is_empty()) {
                        col = col.child(flyout_banner(err.clone(), true));
                    }
                    if command.as_ref().is_some_and(|c| !c.trim().is_empty()) {
                        col = col.child(
                            div().flex().child(
                                BohrButton::new(
                                    "exp-flyout-refresh",
                                    l(locale, "重新执行命令", "Re-run Command"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_ev, _w, _cx| {
                                    act_refresh.dispatch(&DialogsAction::RefreshExperienceFlyout);
                                }),
                            ),
                        );
                    }
                    if !output_text.trim().is_empty() {
                        col = col.child(
                            div()
                                .w_full()
                                .p(px(12.0))
                                .rounded(px(10.0))
                                .bg(rgb(0x0b1020))
                                .border_1()
                                .border_color(palette.card_border)
                                .font_family("Cascadia Mono")
                                .text_size(px(11.5))
                                .line_height(px(18.0))
                                .text_color(rgb(0xe2e8f0))
                                .child(output_text.clone()),
                        );
                    }
                    col.into_any_element()
                }
                ExperienceFlyoutContent::PowerPulse => div().into_any_element(), // Mounted as the checked native experience body.
                ExperienceFlyoutContent::SdkBattery => {
                    twilight_shell::sdk_battery::Battery::flyout().into_any_element()
                }
                ExperienceFlyoutContent::HtmlBridge {
                    plugin_id,
                    experience_id,
                    ..
                } => twilight_shell::html_experience::HtmlExperience::new(
                    plugin_id.clone(),
                    experience_id.clone(),
                    self.model.experience_flyout_title.clone(),
                    twilight_shell::html_experience::Placement::Panel,
                )
                .into_any_element(),
                ExperienceFlyoutContent::Error { plugin_id, message } => div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.fg_muted)
                            .child(plugin_id.clone()),
                    )
                    .child(flyout_banner(message.clone(), true))
                    .into_any_element(),
            }
        };

        let close_svg: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M3 3l8 8M11 3l-8 8"/></svg>"#;

        let backdrop = div()
            .id("experience-flyout-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000047))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                act_backdrop.dispatch(&DialogsAction::CloseExperienceFlyout);
            });
        let panel = div()
            .id("experience-flyout-panel")
            .track_focus(&flyout_focus)
            .on_key_down(move |ev, w, cx| {
                if ev.keystroke.key == "tab" {
                    cx.stop_propagation();
                    w.prevent_default();
                    let mut first_seen = None;
                    loop {
                        if ev.keystroke.modifiers.shift {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                        if trap.contains_focused(w, cx) {
                            break;
                        }
                        let Some(next) = w.focused(cx) else { break };
                        if first_seen.as_ref() == Some(&next) {
                            break;
                        }
                        first_seen.get_or_insert(next);
                    }
                } else if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    act_esc.dispatch(&DialogsAction::CloseExperienceFlyout);
                }
            })
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .w(px(drawer_w))
            .bg(app_bg)
            .border_l_1()
            .border_color(palette.fg.opacity(0.14))
            .shadow(vec![BoxShadow {
                color: rgba(0x00000061).into(),
                offset: point(px(-18.0), px(0.0)),
                blur_radius: px(48.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(40.0))
                    .flex_shrink_0()
                    .pl(px(16.0))
                    .pr(px(4.0))
                    .border_b_1()
                    .border_color(palette.fg.opacity(0.10))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(header_fg)
                            .child(self.model.experience_flyout_title.clone()),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                twilight_ui::audit::record("exp-flyout-close".into(), b, cx)
                            })
                            .id("exp-flyout-close")
                            .track_focus(&first)
                            .tab_stop(true)
                            .role(gpui::Role::Button)
                            .aria_label(l(locale, "关闭", "Close"))
                            .size(px(32.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(palette.fg.opacity(0.10)))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                act_close.dispatch(&DialogsAction::CloseExperienceFlyout);
                            })
                            .child(ui_svg_icon(close_svg, px(14.0), header_fg)),
                    ),
            )
            .child(
                div()
                    .id("experience-flyout-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(
                        self.experience_body.is_none()
                            && !matches!(
                                self.model.experience_flyout.content,
                                ExperienceFlyoutContent::SdkBattery
                                    | ExperienceFlyoutContent::HtmlBridge { .. }
                            ),
                        |d| d.p(px(14.0)),
                    )
                    .child(body_el),
            );
        self.flyout_motion
            .current(self.model.experience_flyout_title.clone(), backdrop, panel)
    }
}
