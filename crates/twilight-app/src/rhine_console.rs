//! ExperienceConsole.vue: the real host workspaces embedded above the live album shelf.
use super::*;
use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::ArchiveTone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Settings,
    Equalizer,
    Dsp,
    Plugins,
    Theme,
    Workshop,
    Zones,
}

impl Panel {
    pub(super) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "settings" => Self::Settings,
            "equalizer" => Self::Equalizer,
            "dsp" | "audio" => Self::Dsp,
            "plugins" => Self::Plugins,
            "theme" | "themes" | "appearance" => Self::Theme,
            "workshop" => Self::Workshop,
            "zones" => Self::Zones,
            _ => return None,
        })
    }
    pub(super) fn tool(self) -> TitleBarTool {
        match self {
            Self::Settings => TitleBarTool::Settings,
            Self::Equalizer | Self::Dsp => TitleBarTool::Dsp,
            Self::Plugins => TitleBarTool::Plugins,
            Self::Theme | Self::Workshop => TitleBarTool::Appearance,
            Self::Zones => TitleBarTool::Zones,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Open(Panel),
    Close,
}

impl TwilightDesktopApp {
    pub(super) fn open_rhine_console(&mut self, panel: Option<Panel>, cx: &mut Context<Self>) {
        let html=super::plugins_controller::PLUGIN_OVERLAY_STORE.read().active_experience.clone();
        let html_permissions=if let Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge{permissions,..})=&html {Some(permissions)}else{None};
        if !self.rhine.active && self.sdk_collection.is_none() && html_permissions.is_none() {
            return;
        }
        if panel == Some(Panel::Plugins) && html_permissions.map_or(!self.rhine.manage_plugins || self.sdk_collection.is_some(),|p|!p.iter().any(|v|v=="plugins:manage")) {
            self.report_error("该体验没有管理扩展的权限".into(), cx);
            return;
        }
        let tool = panel.map(Panel::tool);
        if tool != Some(TitleBarTool::Appearance)
            && !self.request_appearance_transition(
                appearance_controller::AppearanceContinuation::RhinePanel(panel),
                cx,
            )
        {
            return;
        }
        self.set_active_tool(tool, cx);
        if let Some(Panel::Equalizer | Panel::Dsp) = panel
            && let Ok(mut shared) = self.shared.lock()
        {
            shared.dsp_workspace.active_tab = if panel == Some(Panel::Equalizer) {
                AudioWorkspaceTab::Equalizer
            } else {
                AudioWorkspaceTab::DspRack
            };
        }
        cx.notify();
    }

    pub(super) fn request_rhine_exit(&mut self, cx: &mut Context<Self>) {
        if self.request_appearance_transition(
            appearance_controller::AppearanceContinuation::RhineExit,
            cx,
        ) {
            self.set_active_tool(None, cx);
            self.close_native_rhine(cx);
        }
    }

    pub(super) fn render_rhine_console(&self, window: &Window, cx: &App) -> AnyElement {
        let experience = super::plugins_controller::PLUGIN_OVERLAY_STORE.read().active_experience.clone();
        let html_permissions = match &experience {
            Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge { permissions, .. }) => Some(permissions),
            _ => None,
        };
        let html = html_permissions.is_some();
        let manage_plugins = html_permissions.map_or(
            self.rhine.manage_plugins && self.sdk_collection.is_none(),
            |permissions| permissions.iter().any(|p| p == "plugins:manage"),
        );
        let night=if html {ActiveThemeState::for_window(window,cx).is_some_and(|t|t.palette.is_dark)}else if let Some(v)=&self.sdk_collection {v.read(cx).night()}else if let Some(v)=&self.rhine.view {v.read(cx).preferences.theme==ArchiveTone::Night}else{return div().into_any_element()};
        let (bg, ink, muted, line, accent) = if night {
            (0x0a111c, 0xe8edf2, 0x9aa8b6, 0xaab6c433, 0xddb67d)
        } else {
            (0xe8e5e1, 0x232722, 0x74786f, 0x2a312a33, 0xb56834)
        };
        let compact = window.viewport_size().width <= px(760.);
        let Ok(shared) = self.shared.lock() else {
            return div().into_any_element();
        };
        let queue = self.event_queue.clone();
        let active = match shared.active_tool {
            Some(TitleBarTool::Settings) => Some(Panel::Settings),
            Some(TitleBarTool::Dsp) => Some(
                if shared.dsp_workspace.active_tab == AudioWorkspaceTab::Equalizer {
                    Panel::Equalizer
                } else {
                    Panel::Dsp
                },
            ),
            Some(TitleBarTool::Plugins) => Some(Panel::Plugins),
            _ => None,
        };
        let shell = self.shell.read(cx);
        let geom = shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window, cx));
        let content = match shared.active_tool {
            Some(TitleBarTool::Settings) => settings_controller::render_settings_console(
                &shared.settings_workspace,
                queue.clone(),
                window.viewport_size().width.as_f32(),
                shared.inline_mini.clone().into(),
                shared.live_bar.clone(),
                shared
                    .settings_audio_panels
                    .clone()
                    .map(|views| views.map(Into::into)),
            ),
            Some(TitleBarTool::Dsp) => {
                dsp_workspace_controller::render_dsp_console(&shared.dsp_workspace, queue.clone())
            }
            Some(TitleBarTool::Plugins) => {
                plugins_controller::render_plugins_console(&shared.plugins, queue.clone())
            }
            Some(TitleBarTool::Appearance) => appearance_controller::render_appearance_workspace(
                &shared.appearance_workspace,
                queue.clone(),
                shared.draft_bar.clone().into(),
                &shared.bar_preview,
                &shell.model,
                0.,
            ),
            Some(TitleBarTool::Zones) => {
                network_controller::render_zones_view(&shared.zones, queue.clone(), &geom)
            }
            None => div().into_any_element(),
        };
        let close = queue.clone();
        let escape = queue.clone();
        let mut navigation = div()
            .id("rhine-console-navigation")
            .flex()
            .flex_shrink_0()
            .gap(px(if compact { 20. } else { 32. }))
            .border_y_1()
            .border_color(rgba(line))
            .overflow_x_scroll();
        for (panel, id, number, label) in [
            (Panel::Settings, "settings", "01", "终端设置"),
            (Panel::Equalizer, "equalizer", "02", "均衡器"),
            (Panel::Dsp, "dsp", "03", "信号处理"),
            (Panel::Plugins, "plugins", "04", "扩展管理"),
        ] {
            if panel == Panel::Plugins && !manage_plugins {
                continue;
            }
            let q = queue.clone();
            navigation = navigation.child(audit(
                &format!("rhine-console-{id}"),
                div()
                    .id(SharedString::from(format!("rhine-console-tab-{id}")))
                    .role(Role::Button)
                    .aria_label(label)
                    .focusable()
                    .tab_stop(true)
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(12.))
                    .py(px(16.))
                    .border_b_2()
                    .border_color(if active == Some(panel) {
                        rgba((accent << 8) | 255)
                    } else {
                        rgba(0)
                    })
                    .text_color(rgb(if active == Some(panel) { ink } else { muted }))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .cursor_pointer()
                    .focus_visible(|s| s.bg(rgba(0x88888822)))
                    .on_click(move |_, _, cx| {
                        push_event(&q, AppEvent::RhineConsole(Command::Open(panel)));
                        cx.stop_propagation();
                    })
                    .child(div().text_size(px(10.)).child(number))
                    .child(label),
            ));
        }
        div()
            .id("rhine-host-console")
            .occlude()
            .absolute()
            .top(px(30.))
            .bottom_0()
            .left_0()
            .right_0()
            .bg(rgb(bg))
            .text_color(rgb(ink))
            .flex()
            .flex_col()
            .overflow_hidden()
            .px(px(if compact { 16. } else { 36. }))
            .pt(px(if compact { 20. } else { 28. }))
            .when_some(self.rhine.console_focus.as_ref(), |d, f| d.track_focus(f))
            .role(Role::Dialog)
            .aria_label(if html { "Twilight Echo 宿主设置" } else { "莱茵生命控制终端" })
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == "escape" {
                    push_event(&escape, AppEvent::RhineConsole(Command::Close));
                    cx.stop_propagation();
                }
            })
            .child(audit(
                "rhine-console-heading",
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(24.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .line_height(px(46.2))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .child(if html { "TWILIGHT ECHO" } else { "RHINE LAB" }),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .line_height(px(16.5))
                                    .pt(px(6.6))
                                    .h(px(23.1))
                                    .child(if html { "HOST SETTINGS / 宿主设置" } else { "CONTROL TERMINAL / 控制终端" }),
                            ),
                    )
                    .child(audit(
                        "rhine-console-close",
                        div()
                            .id("rhine-console-close-button")
                            .focusable()
                            .tab_stop(true)
                            .role(Role::Button)
                            .aria_label(if html { "返回插件界面" } else { "返回专辑架" })
                            .size(px(40.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_1()
                            .border_color(rgba(line))
                            .cursor_pointer()
                            .focus_visible(|s| s.border_color(rgb(accent)))
                            .on_click(move |_, _, cx| {
                                push_event(&close, AppEvent::RhineConsole(Command::Close));
                                cx.stop_propagation();
                            })
                            .child(twilight_ui::icons::prime_icon("times", px(16.), rgb(ink))),
                    )),
            ))
            .child(navigation)
            .child(
                audit(
                    "rhine-console-content",
                    div()
                        .relative()
                        .size_full()
                        .min_h_0()
                        .child(content),
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .into_any_element()
    }
}

fn audit(id: &str, element: impl IntoElement) -> gpui::Div {
    let id = id.to_owned();
    div()
        .relative()
        .child(element)
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(id.clone(), bounds, cx);
        })
}

#[cfg(test)]
mod tests {
    use super::Panel;
    #[test]
    fn source_panel_names_keep_distinct_audio_targets() {
        for name in [
            "settings",
            "equalizer",
            "dsp",
            "plugins",
            "theme",
            "workshop",
        ] {
            assert!(Panel::parse(name).is_some(), "{name}");
        }
        assert_ne!(Panel::parse("equalizer"), Panel::parse("dsp"));
        assert_eq!(Panel::parse("unknown"), None);
    }
}
