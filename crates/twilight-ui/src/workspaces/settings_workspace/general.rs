use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::*;
use crate::controls::{BohrSelect, BohrSwitch, BohrSwitchSize, SelectOption};
use crate::icons::{prime_icon, ui_svg_icon, ui_svgs};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, Window, div, px, rgb,
};

impl SettingsPageView {
    pub(super) fn render_general(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model;
        let locale = crate::ActiveLocaleState::current(cx);
        let dark = sc.dark;
        let focus_ring = pal.primary;
        let search_bg = crate::ActiveThemeState::try_global(cx)
            .and_then(|t| t.tokens.color_opt("--te-settings-search-bg"))
            .unwrap_or_else(|| if dark { rgb(0x282827) } else { rgb(0xeef0f3) }.into());
        let row_focus_bg = pal.card_bg.blend(search_bg.opacity(0.82));
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let border_c =
            gpui::Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        // Chromium snaps CSS border widths down to whole device pixels.
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let theme = crate::ActiveThemeState::try_global(cx);
        let panel_border = theme.and_then(|t| t.tokens.color_opt("--te-settings-panel-border")).unwrap_or_else(gpui::Hsla::transparent_black);
        let control_shadow = crate::theme_cx::settings_shadow(theme, dark, true);
        let selected_shadow = crate::theme_cx::settings_shadow(theme, dark, false);
        let on_tog_login = self.actions.on_toggle_bool.clone();
        let close_menu = self.actions.on_window_lifecycle.clone();
        let close_value = self.actions.on_window_lifecycle.clone();
        let language_menu = self.actions.on_general.clone();
        let language_value = self.actions.on_general.clone();
        let row_item =
            |id: &'static str, title: &str, sub: &str, right: AnyElement, has_border: bool| {
                let focused = self
                    .anchors
                    .as_ref()
                    .and_then(|a| a.markers.get(id))
                    .is_some_and(|f| f.contains_focused(window, cx));
                self.target(
                    id,
                    div()
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .px(px(16.))
                                .py(px(14.))
                                .rounded(px(12.))
                                .when(focused, |d| {
                                    d.bg(row_focus_bg).shadow(vec![gpui::BoxShadow {
                                        color: focus_ring.opacity(0.54),
                                        offset: gpui::point(px(2.), px(0.)),
                                        blur_radius: px(0.),
                                        spread_radius: px(0.),
                                        inset: true,
                                    }])
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(24.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(15.0))
                                                .line_height(px(21.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(ink)
                                                .child(title.to_owned()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .line_height(px(19.8))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(muted)
                                                .child(sub.to_owned()),
                                        ),
                                )
                                .child(div().flex_shrink_0().child(right)),
                        )
                        .when(has_border, |this| {
                            this.child(div().h(px(1.)).w_full().bg(border_c))
                        }),
                )
            };
        let seg_pill = |id: &'static str,
                        command: GeneralSettingsCommand,
                        icon: &'static str,
                        lbl: &'static str,
                        active: bool| {
            let callback = self.actions.on_general.clone();
            div()
                .on_children_prepainted(move |bounds, _, cx| {
                    crate::audit::record(id.into(), bounds, cx)
                })
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(lbl)
                .aria_toggled(active.into())
                .focusable()
                .tab_stop(true)
                .focus_visible(move |style| style.border_1().border_color(focus_ring))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    if let Some(callback) = &callback {
                        callback(command.clone(), window, cx);
                    }
                })
                .px(px(14.0))
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(if active {
                    gpui::Hsla::from(card_bg)
                } else {
                    gpui::Hsla::transparent_black()
                })
                .when(active, |this| {
                    this.shadow(selected_shadow.clone())
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.6))
                .text_size(px(12.0))
                .line_height(px(19.8))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { ink } else { muted })
                .child(prime_icon(icon, px(12.), if active { ink } else { muted }))
                .child(lbl)
        };
        let segment = || {
            div()
                .p(px(4.))
                .rounded(px(12.))
                .bg(if dark { rgb(0x121212) } else { rgb(0xf1f2f4) })
                .border(border_width)
                .border_color(border_c)
                .flex()
                .items_center()
                .gap(px(4.))
                .flex_shrink_0()
        };
        let section_heading = |title: &'static str| {
            div()
                .text_size(px(14.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .mb(px(8.))
                .child(title)
        };
        pane = pane.child(
                    div()
                        // Let the focused control handle Enter/Space; Space must not also reach
                        // the player's global transport shortcut. Tab follows visual order.
                        .on_key_down(|ev,w,cx|{
                            let m=ev.keystroke.modifiers;
                            if m.control || m.platform || m.alt || m.function {return}
                            match ev.keystroke.key.as_str(){
                                "tab"=>{if m.shift {w.focus_prev(cx)} else {w.focus_next(cx)};cx.stop_propagation();}
                                "space" | "enter" if !m.shift => cx.stop_propagation(),
                                _=>()
                            }
                        })
                        .w_full()
                        .p(px(24.0))
                        .rounded(px(20.0))
                        .bg(gpui::Hsla::from(card_bg).opacity(0.94))
                        .border(border_width)
                        .border_color(panel_border)
                        .shadow(control_shadow.clone())
                        .flex()
                        .flex_col()
                        .css_scope("section", &["glass-card","preview-section"]).css_id("general")
                        .child(section_heading(crate::l(locale, "界面", "Interface")))
                        .child(row_item(
                            "frontend-edition",
                            crate::l(locale, "界面风格", "Interface style"),
                            crate::l(
                                locale,
                                "新版以封面色彩和海报式排版组织页面；经典版保留原来的卡片布局。切换立即生效。",
                                "The new interface builds pages from cover colour and poster type; Classic keeps the original card layouts. Changes apply immediately.",
                            ),
                            segment()
                                .child(seg_pill(
                                    "settings-edition-nova",
                                    GeneralSettingsCommand::FrontendEdition("nova".into()),
                                    "sparkles",
                                    crate::l(locale, "新版", "New"),
                                    m.frontend_edition != "classic",
                                ))
                                .child(seg_pill(
                                    "settings-edition-classic",
                                    GeneralSettingsCommand::FrontendEdition("classic".into()),
                                    "objects-column",
                                    crate::l(locale, "经典版", "Classic"),
                                    m.frontend_edition == "classic",
                                ))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "welcome-screen",
                            crate::l(locale, "欢迎页", "Welcome screen"),
                            crate::l(
                                locale,
                                "再看一次开场动画，并重新选择界面风格。",
                                "Watch the opening again and choose an interface style.",
                            ),
                            self.target("replay-welcome",div().id("replay-welcome").focusable().tab_stop(true).focus_visible(move |style|style.border_color(focus_ring)).role(gpui::Role::Button).aria_label(crate::l(locale, "重新观看欢迎页", "Replay welcome screen")).cursor_pointer()
                            .on_click({let cb=self.actions.on_general.clone();move|_,w,a|if let Some(cb)=&cb{cb(GeneralSettingsCommand::ReplayWelcome,w,a)}})
                                .px(px(14.0))
                                .h(px(34.0))
                                .rounded_full()
                                .bg(if dark { rgb(0x282827) } else { rgb(0xeef0f3) })
                                .border(border_width)
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(ui_svg_icon(ui_svgs::SPARKLES, px(12.5), ink))
                                .child(crate::l(locale, "重新观看", "Replay"))
                                .css_scope("button", &["soft-button"])
                                .style_states(move |button, css| button.hover(move |style| {
                                    css.hover(style.bg(if dark { rgb(0x323230) } else { rgb(0xe2e5ea) }))
                                }))).into_any_element(),
                            false,
                        ))
                        .child(div().mt(px(24.)).child(section_heading(crate::l(locale, "操作习惯", "Behavior"))))
                        .child(row_item(
                            "track-activation",
                            crate::l(locale, "歌曲列表播放方式", "Track list playback"),
                            crate::l(
                                locale,
                                "选择普通左键单击还是双击播放；右键始终只打开菜单，不改变选中状态。",
                                "Choose single-click or double-click to play; right-click always opens the context menu without changing selection.",
                            ),
                            segment()
                                .child(seg_pill(
                                    "settings-activation-single",
                                    GeneralSettingsCommand::TrackActivation("singleClick".into()),
                                    "bolt",
                                    crate::l(locale, "单击播放", "Single click"),
                                    m.track_activation_mode == "singleClick",
                                ))
                                .child(seg_pill(
                                    "settings-activation-double",
                                    GeneralSettingsCommand::TrackActivation("doubleClick".into()),
                                    "clone",
                                    crate::l(locale, "双击播放", "Double click"),
                                    m.track_activation_mode == "doubleClick",
                                ))
                                .into_any_element(),
                            false,
                        ))
                        .child(div().mt(px(24.)).child(section_heading(crate::l(locale, "启动与窗口", "Startup & Window"))))
                        .child(row_item(
                            "home-page-mode",
                            crate::l(locale, "首页内容模式", "Home page mode"),
                            crate::l(
                                locale,
                                "选择首页展示本地音乐为主还是流媒体为主的内容；自动模式下无本地音乐时显示流媒体首页。",
                                "Choose whether Home prioritizes local music or streaming; Auto shows Streaming Home when no local music is present.",
                            ),
                            segment()
                                .child(seg_pill(
                                    "settings-home-auto",
                                    GeneralSettingsCommand::HomeMode("auto".into()),
                                    "sparkles",
                                    crate::l(locale, "自动", "Auto"),
                                    m.home_page_mode == "auto",
                                ))
                                .child(seg_pill(
                                    "settings-home-local",
                                    GeneralSettingsCommand::HomeMode("local".into()),
                                    "folder-open",
                                    crate::l(locale, "本地音乐为主", "Local first"),
                                    m.home_page_mode == "local",
                                ))
                                .child(seg_pill(
                                    "settings-home-streaming",
                                    GeneralSettingsCommand::HomeMode("streaming".into()),
                                    "cloud",
                                    crate::l(locale, "流媒体为主", "Streaming first"),
                                    m.home_page_mode == "streaming",
                                ))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "launch-at-login",
                            crate::l(locale, "开机自动启动", "Launch at startup"),
                            crate::l(locale, "在系统启动时自动在后台运行。", "Automatically start in the background when the system boots."),
                            BohrSwitch::new(format!("{}-gen-login", self.id), m.launch_at_login)
                                .settings_style()
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_login {
                                        cb("launchAtLogin", v, w, a);
                                    }
                                })
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "language",
                            &m.language_ui.title,
                            &m.language_ui.description,
                            BohrSelect::new("settings-language", m.language.clone(), vec![
                                SelectOption::new("system", m.language_ui.system_label.clone()),
                                SelectOption::new("zh-CN", m.language_ui.chinese_label.clone()),
                                SelectOption::new("en-US", m.language_ui.english_label.clone())])
                                .settings_style().css_classes(&["preview-select"]).w(px(200.)).open(m.language_ui.open)
                                .on_toggle(move |open, w, cx| { if let Some(callback) = &language_menu { callback(GeneralSettingsCommand::LanguageMenu(open), w, cx); } })
                                .on_select(move |value, w, cx| { if let Some(callback) = &language_value { callback(GeneralSettingsCommand::Language(value.to_string()), w, cx); } })
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "close-window",
                            crate::l(locale, "关闭主窗口时", "When closing main window"),
                            crate::l(locale, "选择点击关闭按钮后的应用行为。", "Choose what happens when you click the window close button."),
                            BohrSelect::new("settings-close-behavior", m.window_lifecycle.close_behavior.clone(), vec![
                                SelectOption::new("tray", crate::l(locale, "最小化到系统托盘", "Minimize to system tray")),
                                SelectOption::new("miniPlayer", crate::l(locale, "切换为迷你播放器", "Switch to Mini Player")),
                                SelectOption::new("quit", crate::l(locale, "退出应用", "Quit app")),
                            ])
                                .settings_style().css_classes(&["preview-select"]).w(px(216.0)).open(m.window_lifecycle.close_menu)
                                .on_toggle(move |open, w, a| { if let Some(cb) = &close_menu { cb(WindowLifecycleCommand::CloseMenu(open), w, a); } })
                                .on_select(move |value, w, a| { if let Some(cb) = &close_value { cb(WindowLifecycleCommand::CloseBehavior(value.to_string()), w, a); } })
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "onboarding",
                            crate::l(locale, "欢迎向导", "Welcome Tour"),
                            crate::l(
                                locale,
                                "重新走一遍首次使用引导：外观、听歌偏好、曲库与声音设置。",
                                "Walk through first-time setup again: appearance, listening preferences, library, and audio settings.",
                            ),
                            self.target("reopen-onboarding",div().id("reopen-onboarding").focusable().tab_stop(true).focus_visible(move |style|style.border_color(focus_ring)).role(gpui::Role::Button).aria_label(crate::l(locale, "重新打开欢迎向导", "Reopen Welcome Tour")).cursor_pointer()
                            .on_click({let cb=self.actions.on_reopen_onboarding.clone();move|_,w,a|if let Some(cb)=&cb{cb(w,a)}})
                                .px(px(14.0))
                                .h(px(34.0))
                                .rounded_full()
                                .bg(if dark { rgb(0x282827) } else { rgb(0xeef0f3) })
                                .border(border_width)
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(ui_svg_icon(ui_svgs::SPARKLES, px(12.5), ink))
                                .child(crate::l(locale, "重新打开", "Reopen"))
                                .css_scope("button", &["soft-button"])
                                .style_states(move |button, css| button.hover(move |style| {
                                    css.hover(style.bg(if dark { rgb(0x323230) } else { rgb(0xe2e5ea) }))
                                }))).into_any_element(),
                            false,
                        )),
                );
        pane
    }
}
