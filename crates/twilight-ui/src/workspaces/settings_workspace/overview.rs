use super::super::{WorkspacePalette, section_heading, workspace_card, workspace_palette};
use super::SettingsPageView;
use super::bpm_cache_size_label;
use super::helpers::{SectionColors, settings_section_icon};
use super::types::*;
use crate::audit;
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrSelect, BohrSwitch, BohrSwitchSize,
    SelectOption,
};
use crate::icons::prime_icon;
use crate::locale::{ActiveLocaleState, UiLocale, l};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled, Window, canvas, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// View-model for [`SettingsQuickSetup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsQuickSetupModel {
    pub open: bool,
    pub folder_count: usize,
    pub device_name: String,
    pub theme_name: String,
}

impl Default for SettingsQuickSetupModel {
    fn default() -> Self {
        Self {
            open: true,
            folder_count: 0,
            device_name: "跟随系统默认设备".into(),
            theme_name: "默认主题 · 跟随系统".into(),
        }
    }
}

#[derive(Clone, Default)]
pub struct SettingsQuickSetupActions {
    pub on_toggle_open: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_navigate: Option<Rc<dyn Fn(&'static str, &mut Window, &mut App)>>,
}

/// Collapsible quick-setup banner (`SettingsQuickSetup.vue`).
#[derive(IntoElement)]
pub struct SettingsQuickSetup {
    flow: crate::presence_motion::FlowScope, tier:u32,
    id: ElementId,
    model: SettingsQuickSetupModel,
    actions: SettingsQuickSetupActions,
    style: StyleRefinement,
}

impl SettingsQuickSetup {
    pub fn new(id: impl Into<ElementId>, model: SettingsQuickSetupModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: SettingsQuickSetupActions::default(),
            flow:Default::default(),tier:280,
            style: StyleRefinement::default(),
        }
    }

    pub(super) fn motion(mut self, flow:crate::presence_motion::FlowScope,tier:u32)->Self{self.flow=flow;self.tier=tier;self}
    pub fn actions(mut self, actions: SettingsQuickSetupActions) -> Self {
        self.actions = actions;
        self
    }
}

impl Styled for SettingsQuickSetup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingsQuickSetup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let pal = workspace_palette(cx);
        let dark = pal.is_dark;
        let on_tog = self.actions.on_toggle_open.clone();
        let next_open = !self.model.open;
        let tile_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let tile_hover = if dark {
            rgba(0xffffff10)
        } else {
            rgba(0x0f172a0c)
        };

        let mut card = workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(section_heading(
                    l(locale, "快速配置", "Quick Setup"),
                    l(
                        locale,
                        "按需要调整，默认配置即可开始听歌。",
                        "Adjust as needed; defaults are ready for listening.",
                    ),
                    &pal,
                ))
                .child(
                    BohrButton::new(
                        format!("{}-tog", self.id),
                        if self.model.open {
                            l(locale, "收起", "Collapse")
                        } else {
                            l(locale, "展开", "Expand")
                        },
                    )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .trailing_icon(if self.model.open {
                        twilight_theme::ThemeIconSlot::NavigationCollapse
                    } else {
                        twilight_theme::ThemeIconSlot::NavigationExpand
                    })
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(next_open, w, a);
                        }
                    }),
                ),
        );

        let body=if self.model.open {
            let body=div().flex().flex_col().gap(px(10.)).child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "各项均可按需配置；只在线听歌时，可以跳过本地文件夹。",
                        "Everything is optional; skip local folders if you only stream online.",
                    )),
            );
            let folder_sub = if locale.is_en() {
                format!("{} folders added", self.model.folder_count)
            } else {
                format!("已添加 {} 个文件夹", self.model.folder_count)
            };
            let device_sub = if locale.is_en() && self.model.device_name == "跟随系统默认设备" {
                "Follow system default device".to_string()
            } else {
                self.model.device_name.clone()
            };
            let theme_sub = if locale.is_en() && self.model.theme_name == "默认主题 · 跟随系统" {
                "Default Theme · Follow system".to_string()
            } else {
                self.model.theme_name.clone()
            };
            let cards = [
                (
                    "library-folders",
                    l(locale, "添加本地音乐", "Add Local Music"),
                    folder_sub,
                    "folder-open",
                ),
                (
                    "audio-device",
                    l(locale, "选择声音输出", "Choose Audio Output"),
                    device_sub,
                    "volume-up",
                ),
                (
                    "color-mode",
                    l(locale, "调整主题", "Adjust Theme"),
                    theme_sub,
                    "palette",
                ),
            ];
            let mut row = div().flex().flex_wrap().gap(px(10.0));
            for (target, title, sub, icon_name) in cards {
                let on_nav = self.actions.on_navigate.clone();
                row = row.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-q-{target}",
                            self.id
                        ))))
                        .flex_1()
                        .min_w(px(200.0))
                        .px(px(14.0))
                        .py(px(11.0))
                        .rounded(px(12.0))
                        .bg(tile_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(tile_hover).border_color(pal.primary.opacity(0.35)))
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_nav {
                                cb(target, w, a);
                            }
                        })
                        .child(prime_icon(icon_name, px(15.0), pal.primary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.fg_muted)
                                        .text_ellipsis()
                                        .child(sub),
                                ),
                        )
                        .child(prime_icon("arrow-right", px(12.0), pal.fg_muted)),
                );
            }
            Some(body.child(row).into_any_element())
        }else{None};
        card=card.child(crate::presence_motion::DisclosureSlot{key:"quick-setup",body,scope:self.flow,tier:self.tier});

        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

pub(crate) fn normalize_theme_mode_key(raw: &str) -> &'static str {
    match raw.trim() {
        "pureWhite" | "light" => "pureWhite",
        "dark" => "dark",
        _ => "system",
    }
}

pub(crate) fn theme_mode_label(raw: &str) -> &'static str {
    theme_mode_label_for(raw, UiLocale::ZhCn)
}

pub(crate) fn theme_mode_label_for(raw: &str, locale: UiLocale) -> &'static str {
    match normalize_theme_mode_key(raw) {
        "pureWhite" => l(locale, "浅色", "Light"),
        "dark" => l(locale, "深色", "Dark"),
        _ => l(locale, "跟随系统", "Follow system"),
    }
}

pub(crate) fn overview_density_label(m: &SettingsPageModel) -> &'static str {
    overview_density_label_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_density_label_for(m: &SettingsPageModel, locale: UiLocale) -> &'static str {
    match m.appearance.ui_density.as_str() {
        "compact" => l(locale, "紧凑密度", "Compact density"),
        "comfortable" => l(locale, "宽松密度", "Comfortable density"),
        "standard" => l(locale, "标准密度", "Standard density"),
        _ if m.compact_density => l(locale, "紧凑密度", "Compact density"),
        _ if !m.ui_density_label.is_empty() => match m.ui_density_label.as_str() {
            "紧凑密度" => l(locale, "紧凑密度", "Compact density"),
            "宽松密度" => l(locale, "宽松密度", "Comfortable density"),
            _ => l(locale, "标准密度", "Standard density"),
        },
        _ => l(locale, "标准密度", "Standard density"),
    }
}

pub(crate) fn overview_theme_summary(m: &SettingsPageModel) -> String {
    overview_theme_summary_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_theme_summary_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    let raw = m.quick_setup.theme_name.trim();
    let base = raw
        .rsplit_once('·')
        .and_then(|(head, tail)| {
            let tail = tail.trim();
            matches!(
                tail,
                "跟随系统" | "浅色" | "深色" | "系统" | "Follow system" | "Light" | "Dark" | "System"
            )
            .then_some(head.trim())
        })
        .unwrap_or(raw);
    let base = if base.is_empty() || (locale.is_en() && base == "默认主题") {
        l(locale, "默认主题", "Default Theme")
    } else {
        base
    };
    format!(
        "{base} · {}",
        theme_mode_label_for(&m.appearance.theme_mode, locale)
    )
}

pub(crate) fn overview_device_summary(m: &SettingsPageModel) -> String {
    overview_device_summary_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_device_summary_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    let dev_id = m.playback.device.trim();
    if dev_id.is_empty() || dev_id == "auto" {
        return l(locale, "跟随系统默认设备", "Follow system default device").into();
    }
    for d in &m.playback.devices {
        let id = d["id"].as_str().unwrap_or("");
        if id == dev_id
            && let Some(label) = d["label"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| d["name"].as_str().filter(|s| !s.trim().is_empty()))
        {
            return label.to_string();
        }
    }
    if !m.quick_setup.device_name.trim().is_empty()
        && m.quick_setup.device_name != "跟随系统默认设备"
        && m.quick_setup.device_name != "默认系统输出设备"
    {
        return m.quick_setup.device_name.clone();
    }
    dev_id.to_string()
}

pub(crate) fn overview_audio_meta(m: &SettingsPageModel) -> String {
    overview_audio_meta_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_audio_meta_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    let backend_id = m.playback.backend.trim();
    let backend_label = m
        .playback
        .backends
        .iter()
        .find(|(id, _)| id == backend_id)
        .map(|(_, label)| label.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(match backend_id {
            "wasapi" | "wasapiShared" | "wasapiExclusive" => "WASAPI",
            "asio" => "ASIO",
            "" => l(locale, "默认引擎", "Default Engine"),
            other => other,
        });
    let output_label = if m.playback.exclusive || m.wasapi_exclusive {
        if locale.is_en() {
            format!("{backend_label} Exclusive")
        } else {
            format!("{backend_label} 独占")
        }
    } else {
        backend_label.to_string()
    };
    let dsp_label = if m.dsp_enabled {
        l(locale, "DSP 已开启", "DSP On")
    } else {
        l(locale, "DSP 直通", "DSP Bypass")
    };
    format!("{output_label} · {dsp_label}")
}

pub(crate) fn overview_library_summary(m: &SettingsPageModel) -> String {
    overview_library_summary_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_library_summary_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    if m.library_scan_busy {
        if !m.library_scan_progress_text.trim().is_empty() {
            return m.library_scan_progress_text.clone();
        }
        if !m.library_scan_status.trim().is_empty() {
            return m.library_scan_status.clone();
        }
    }
    let count = if !m.library_folders.is_empty() {
        m.library_folders.len()
    } else {
        m.quick_setup.folder_count
    };
    if count > 0 {
        if locale.is_en() {
            format!("{count} music folders added")
        } else {
            format!("已添加 {count} 个音乐文件夹")
        }
    } else {
        l(locale, "暂未添加本地文件夹", "No local folders added").into()
    }
}

pub(crate) fn overview_storage_meta(m: &SettingsPageModel) -> String {
    overview_storage_meta_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_storage_meta_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    if locale.is_en() {
        format!(
            "{} · Cache {}",
            if m.watch_library {
                "Watch On"
            } else {
                "Watch Off"
            },
            bpm_cache_size_label(m.cache_bytes)
        )
    } else {
        format!(
            "{} · 缓存 {}",
            if m.watch_library {
                "实时监控已开启"
            } else {
                "实时监控已关闭"
            },
            bpm_cache_size_label(m.cache_bytes)
        )
    }
}

pub(crate) fn overview_version_title(m: &SettingsPageModel) -> String {
    let v = m.app_version.trim();
    if v.is_empty() {
        "Twilight Echo".into()
    } else {
        format!("Twilight Echo v{v}")
    }
}

pub(crate) fn overview_system_meta(m: &SettingsPageModel) -> String {
    overview_system_meta_for(m, UiLocale::ZhCn)
}

pub(crate) fn overview_system_meta_for(m: &SettingsPageModel, locale: UiLocale) -> String {
    if locale.is_en() {
        format!(
            "Global shortcuts {} · SMTC {}",
            if m.global_shortcuts { "on" } else { "off" },
            if m.smtc_enabled { "on" } else { "off" }
        )
    } else {
        format!(
            "全局快捷键{} · 系统媒体控制{}",
            if m.global_shortcuts { "已开启" } else { "已关闭" },
            if m.smtc_enabled { "已开启" } else { "已关闭" }
        )
    }
}

pub(crate) fn overview_directory_groups()
-> Vec<(&'static str, Vec<&'static SettingsSectionInfo>)> {
    overview_directory_groups_for(UiLocale::ZhCn)
}

pub(crate) fn overview_directory_groups_for(
    locale: UiLocale,
) -> Vec<(&'static str, Vec<&'static SettingsSectionInfo>)> {
    let groups = [
        (SettingsSectionGroup::Start, l(locale, "常规", "General")),
        (SettingsSectionGroup::Interface, l(locale, "界面", "Interface")),
        (SettingsSectionGroup::Sound, l(locale, "声音", "Sound")),
        (SettingsSectionGroup::Library, l(locale, "音乐库", "Library")),
        (SettingsSectionGroup::Connect, l(locale, "连接", "Connections")),
        (SettingsSectionGroup::System, l(locale, "系统", "System")),
    ];
    groups
        .into_iter()
        .filter_map(|(group, label)| {
            let items: Vec<&'static SettingsSectionInfo> = ALL_SETTINGS_SECTIONS
                .iter()
                .filter(|sec| sec.group == group && sec.key != SettingsSectionKey::Overview)
                .collect();
            (!items.is_empty()).then_some((label, items))
        })
        .collect()
}

fn section_tone_colors(key: SettingsSectionKey, dark: bool, primary: Hsla) -> (Hsla, Hsla) {
    let fg: Hsla = match key {
        SettingsSectionKey::Overview | SettingsSectionKey::Updates => {
            if dark {
                rgb(0x7aa2ff).into()
            } else {
                primary
            }
        }
        SettingsSectionKey::General => rgb(if dark { 0xcbd5e1 } else { 0x475569 }).into(),
        SettingsSectionKey::Appearance => rgb(if dark { 0xfb926c } else { 0xd95b38 }).into(),
        SettingsSectionKey::Interface => rgb(if dark { 0x4fd1c5 } else { 0x0d8a7c }).into(),
        SettingsSectionKey::Lyrics => rgb(if dark { 0xfbbf24 } else { 0xb7740c }).into(),
        SettingsSectionKey::Playback => rgb(if dark { 0xfb7185 } else { 0xcf3b5c }).into(),
        SettingsSectionKey::Library => rgb(if dark { 0x60a5fa } else { 0x2563eb }).into(),
        SettingsSectionKey::Storage => rgb(if dark { 0x4ade80 } else { 0x15803d }).into(),
        SettingsSectionKey::Connections => rgb(if dark { 0x38bdf8 } else { 0x087ea4 }).into(),
        SettingsSectionKey::Hotkeys => rgb(if dark { 0x748ffc } else { 0x3b5bdb }).into(),
        SettingsSectionKey::System => rgb(if dark { 0x94a3b8 } else { 0x526071 }).into(),
    };
    let bg = fg.opacity(if dark { 0.16 } else { 0.13 });
    (bg, fg)
}

impl SettingsPageView {
    /// The tile colours for a section: the default preset's own section colour, else the original tone.
    fn section_tone(&self, key: SettingsSectionKey, dark: bool, primary: Hsla) -> (Hsla, Hsla) {
        if self.echo.is_none() {
            return section_tone_colors(key, dark, primary);
        }
        let fg = super::echo::ink_of(key, dark);
        (fg.opacity(if dark { 0.16 } else { 0.1 }), fg)
    }

    pub(super) fn render_overview(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = ActiveLocaleState::current(cx);
        let m = &self.model;
        let dark = sc.dark;
        let border_c = sc.border_c;
        let card_bg = sc.card_bg;
        let inner_bg = sc.inner_bg;
        let ink = sc.ink;
        let muted = sc.muted;
        let hover_bg = if dark {
            rgba(0xffffff0f)
        } else {
            rgba(0x0f172a0c)
        };
        let hover_border = pal.primary.opacity(0.32);

        let summary_tile = |id: String,
                            sec_key: SettingsSectionKey,
                            eyebrow: &'static str,
                            title: String,
                            sub: String,
                            on_nav: Option<
            Rc<dyn Fn(SettingsSectionKey, Option<String>, &mut Window, &mut App)>,
        >| {
            let (tint_bg, tint_fg) = self.section_tone(sec_key, dark, pal.primary);
            div()
                .id(ElementId::Name(SharedString::from(id)))
                .flex_1()
                .min_w_0()
                .px(px(16.0))
                .py(px(14.0))
                .rounded(px(14.0))
                .bg(inner_bg)
                .border_1()
                .border_color(border_c)
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).border_color(hover_border))
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_nav {
                        cb(sec_key, None, w, a);
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(12.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(34.0))
                                .mt(px(1.0))
                                .flex_shrink_0()
                                .rounded(px(9.0))
                                .bg(tint_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(settings_section_icon(sec_key, px(15.0), tint_fg)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .flex_1()
                                .min_w_0()
                                .child(div().text_size(px(12.0)).text_color(muted).child(eyebrow))
                                .child(
                                    div()
                                        .text_size(px(14.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ink)
                                        .text_ellipsis()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .line_height(px(18.0))
                                        .text_color(muted)
                                        .child(sub),
                                ),
                        ),
                )
                .child(
                    div()
                        .mt(px(8.0))
                        .flex_shrink_0()
                        .child(prime_icon("angle-right", px(13.0), muted)),
                )
        };

        let on_sel1 = self.actions.on_select_section.clone();
        let on_sel2 = self.actions.on_select_section.clone();
        let on_sel3 = self.actions.on_select_section.clone();
        let on_sel4 = self.actions.on_select_section.clone();
        let on_tog_lyr = self.actions.on_toggle_bool.clone();
        let on_tog_dsp = self.actions.on_toggle_bool.clone();
        let on_open_dsp = self.actions.on_open_dsp_rack.clone();
        let on_lifecycle_toggle = self.actions.on_window_lifecycle.clone();
        let on_lifecycle_select = self.actions.on_window_lifecycle.clone();
        let close_menu_state =
            window.use_keyed_state("overview-close-menu-open", cx, |_, _| false);

        let active_mode = normalize_theme_mode_key(&m.appearance.theme_mode);
        let appearance_summary = format!(
            "{} · {}",
            if m.use_cover_theme {
                l(locale, "封面取色已开启", "Cover accent on")
            } else {
                l(locale, "固定主题色", "Fixed theme accent")
            },
            overview_density_label_for(m, locale)
        );

        let control_row =
            |title: &'static str, sub: &'static str, right: AnyElement, has_border: bool| {
                div()
                    .w_full()
                    .py(px(15.0))
                    .when(has_border, |this| this.border_b_1().border_color(border_c))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(title),
                            )
                            .child(div().text_size(px(12.0)).text_color(muted).child(sub)),
                    )
                    .child(div().flex_shrink_0().child(right))
            };

        let mut color_pills = div()
            .flex()
            .flex_row()
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(inner_bg)
            .border_1()
            .border_color(border_c)
            .gap(px(2.0));
        for (value, label, icon_name) in [
            ("system", l(locale, "系统", "System"), "desktop"),
            ("pureWhite", l(locale, "浅色", "Light"), "sun"),
            ("dark", l(locale, "深色", "Dark"), "moon"),
        ] {
            let selected = active_mode == value;
            let on_app = self.actions.on_appearance.clone();
            let mode_audit_id = format!("{}-ov-mode-{value}", self.id);
            let pill_bg = if selected {
                if dark {
                    rgba(0xffffff16)
                } else {
                    rgba(0x0f172a14)
                }
            } else {
                rgba(0x00000000)
            };
            let pill_hover = if dark {
                rgba(0xffffff0c)
            } else {
                rgba(0x0f172a0a)
            };
            let fg = if selected { ink } else { muted };
            color_pills = color_pills.child(
                div()
                    .id(ElementId::Name(SharedString::from(mode_audit_id.clone())))
                    .relative()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(pill_bg)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .when(!selected, |d| d.hover(move |s| s.bg(pill_hover)))
                    .on_click(move |_, w, a| {
                        if !selected
                            && let Some(cb) = &on_app
                        {
                            cb(AppearanceSettingsCommand::SetThemeMode(value.into()), w, a);
                        }
                    })
                    .child(prime_icon(icon_name, px(12.0), fg))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(fg)
                            .child(label),
                    )
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, app| {
                                audit::record(mode_audit_id.clone(), vec![b], app);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }

        let close_menu_open = *close_menu_state.read(cx);
        let close_select = BohrSelect::new(
            format!("{}-ov-close-select", self.id),
            m.window_lifecycle.close_behavior.clone(),
            vec![
                SelectOption::new("tray", l(locale, "最小化到系统托盘", "Minimize to tray")),
                SelectOption::new("miniPlayer", l(locale, "切换为迷你播放器", "Switch to Mini Player")),
                SelectOption::new("quit", l(locale, "直接退出应用", "Quit application")),
            ],
        )
        .settings_style()
        .w(px(216.0))
        .open(close_menu_open)
        .on_toggle({
            let close_menu_state = close_menu_state.clone();
            move |open, w, a| {
                close_menu_state.update(a, |v, _| *v = open);
                if let Some(cb) = &on_lifecycle_toggle {
                    cb(WindowLifecycleCommand::CloseMenu(open), w, a);
                }
                w.refresh();
            }
        })
        .on_select({
            let close_menu_state = close_menu_state;
            move |value, w, a| {
                close_menu_state.update(a, |v, _| *v = false);
                if let Some(cb) = &on_lifecycle_select {
                    cb(
                        WindowLifecycleCommand::CloseBehavior(value.to_string()),
                        w,
                        a,
                    );
                }
                w.refresh();
            }
        });

        let mut directory_groups_col = div().flex().flex_col().gap(px(18.0));
        for (group_label, items) in overview_directory_groups_for(locale) {
            let mut grid = div().flex().flex_col().gap(px(10.0));
            for pair in items.chunks(2) {
                let mut row = div().flex().flex_row().gap(px(12.0));
                for sec in pair {
                    let key = sec.key;
                    let on_sel = self.actions.on_select_section.clone();
                    let (tint_bg, tint_fg) = self.section_tone(key, dark, pal.primary);
                    let dir_audit_id = format!("{}-ov-dir-{}", self.id, sec.id_str);
                    row = row.child(
                        div()
                            .id(ElementId::Name(SharedString::from(dir_audit_id.clone())))
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .px(px(16.0))
                            .py(px(14.0))
                            .rounded(px(14.0))
                            .bg(inner_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg).border_color(hover_border))
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_sel {
                                    cb(key, None, w, a);
                                }
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .gap(px(12.0))
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .size(px(34.0))
                                            .mt(px(1.0))
                                            .flex_shrink_0()
                                            .rounded(px(9.0))
                                            .bg(tint_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(settings_section_icon(key, px(15.0), tint_fg)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.0))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(px(14.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(ink)
                                                    .child(sec.localized_label(locale)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .line_height(px(18.5))
                                                    .text_color(muted)
                                                    .child(sec.localized_description(locale)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(px(8.0))
                                    .flex_shrink_0()
                                    .child(prime_icon("angle-right", px(13.0), muted)),
                            )
                            .child(
                                canvas(
                                    |b, _, _| b,
                                    move |b, _, _, app| {
                                        audit::record(dir_audit_id.clone(), vec![b], app);
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            ),
                    );
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1().min_w_0());
                }
                grid = grid.child(row);
            }
            directory_groups_col = directory_groups_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(group_label),
                    )
                    .child(grid),
            );
        }

        pane = pane.child(
            div()
                .w_full()
                .p(px(22.0))
                .rounded(px(18.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_c)
                .flex()
                .flex_col()
                .gap(px(24.0))
                // 2x2 Summary Cards
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(12.0))
                                .child(summary_tile(
                                    format!("{}-ov-app", self.id),
                                    SettingsSectionKey::Appearance,
                                    l(locale, "外观与主题", "Appearance & Theme"),
                                    overview_theme_summary_for(m, locale),
                                    appearance_summary,
                                    on_sel1,
                                ))
                                .child(summary_tile(
                                    format!("{}-ov-snd", self.id),
                                    SettingsSectionKey::Playback,
                                    l(locale, "声音与输出", "Sound & Output"),
                                    overview_device_summary_for(m, locale),
                                    overview_audio_meta_for(m, locale),
                                    on_sel2,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(12.0))
                                .child(summary_tile(
                                    format!("{}-ov-lib", self.id),
                                    SettingsSectionKey::Library,
                                    l(locale, "媒体库与缓存", "Library & Cache"),
                                    overview_library_summary_for(m, locale),
                                    overview_storage_meta_for(m, locale),
                                    on_sel3,
                                ))
                                .child(summary_tile(
                                    format!("{}-ov-ver", self.id),
                                    SettingsSectionKey::Updates,
                                    l(locale, "版本与控制", "Version & Controls"),
                                    overview_version_title(m),
                                    overview_system_meta_for(m, locale),
                                    on_sel4,
                                )),
                        ),
                )
                // 常用控制
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .pb(px(4.0))
                                .text_size(px(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(l(locale, "常用控制", "Quick Controls")),
                        )
                        .child(control_row(
                            l(locale, "色彩模式", "Color Mode"),
                            l(
                                locale,
                                "快速切换浅色、深色或跟随系统外观。",
                                "Quickly switch between light, dark, or system appearance.",
                            ),
                            color_pills.into_any_element(),
                            true,
                        ))
                        .child(control_row(
                            l(locale, "桌面歌词", "Desktop Lyrics"),
                            l(
                                locale,
                                "在桌面悬浮显示当前播放歌曲的同步歌词。",
                                "Display floating synchronized lyrics on your desktop.",
                            ),
                            div()
                                .child(
                                    BohrSwitch::new(
                                        format!("{}-ov-dlyr", self.id),
                                        m.desktop_lyrics_enabled,
                                    )
                                    .settings_style()
                                    .size(BohrSwitchSize::Md)
                                    .on_toggle(move |v, w, a| {
                                        if let Some(cb) = &on_tog_lyr {
                                            cb("desktopLyrics", v, w, a);
                                        }
                                    }),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(control_row(
                            l(locale, "DSP 声音处理", "DSP Audio Processing"),
                            l(
                                locale,
                                "启用均衡器、响度归一化、交叉馈送与脉冲响应卷积。",
                                "Enable equalizer, loudness normalization, crossfeed, and convolver.",
                            ),
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    BohrButton::new(
                                        format!("{}-ov-open-eq", self.id),
                                        l(locale, "打开均衡器", "Open Equalizer"),
                                    )
                                    .variant(BohrButtonVariant::Soft)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_open_dsp {
                                            cb(w, a);
                                        }
                                    }),
                                )
                                .child(
                                    BohrSwitch::new(format!("{}-ov-dsp", self.id), m.dsp_enabled)
                                        .settings_style()
                                        .size(BohrSwitchSize::Md)
                                        .on_toggle(move |v, w, a| {
                                            if let Some(cb) = &on_tog_dsp {
                                                cb("dspEnabled", v, w, a);
                                            }
                                        }),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(control_row(
                            l(locale, "关闭主窗口时", "When Closing Window"),
                            l(
                                locale,
                                "选择点击窗口关闭按钮后的默认行为。",
                                "Choose the default action when clicking the window close button.",
                            ),
                            close_select.into_any_element(),
                            false,
                        )),
                )
                // 全部设置
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(l(locale, "全部设置", "All Settings")),
                        )
                        .child(directory_groups_col),
                ),
        );
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_summaries_reflect_live_state_accurately() {
        let mut model = SettingsPageModel::default();
        model.quick_setup.theme_name = "默认主题".into();
        model.appearance.theme_mode = "system".into();
        model.appearance.ui_density = "comfortable".into();
        model.use_cover_theme = true;
        assert_eq!(overview_theme_summary(&model), "默认主题 · 跟随系统");
        assert_eq!(overview_density_label(&model), "宽松密度");

        model.playback.device = "dev-dac".into();
        model.playback.devices = vec![serde_json::json!({
            "id": "dev-dac",
            "label": "FiiO K7 (USB Audio)"
        })];
        model.playback.backend = "wasapi".into();
        model.playback.backends = vec![("wasapi".into(), "WASAPI".into())];
        model.playback.exclusive = true;
        model.dsp_enabled = true;
        assert_eq!(overview_device_summary(&model), "FiiO K7 (USB Audio)");
        assert_eq!(overview_audio_meta(&model), "WASAPI 独占 · DSP 已开启");

        model.library_scan_busy = true;
        model.library_scan_progress_text = "正在解析元数据：12 / 48 个文件".into();
        assert_eq!(
            overview_library_summary(&model),
            "正在解析元数据：12 / 48 个文件"
        );
        model.library_scan_busy = false;
        model.library_folders = vec!["D:/Music".into(), "E:/Lossless".into()];
        assert_eq!(overview_library_summary(&model), "已添加 2 个音乐文件夹");

        model.cache_bytes = 25 * 1024 * 1024;
        model.watch_library = false;
        assert_eq!(overview_storage_meta(&model), "实时监控已关闭 · 缓存 25.0 MB");

        model.global_shortcuts = true;
        model.smtc_enabled = false;
        assert_eq!(
            overview_system_meta(&model),
            "全局快捷键已开启 · 系统媒体控制已关闭"
        );
    }

    #[test]
    fn overview_directory_lists_all_11_non_overview_categories_across_6_groups() {
        let groups = overview_directory_groups();
        assert_eq!(groups.len(), 6);
        let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
        assert_eq!(total, 11);
        assert_eq!(groups[0].0, "常规");
        assert_eq!(groups[0].1[0].key, SettingsSectionKey::General);
        assert_eq!(groups[5].0, "系统");
        assert_eq!(groups[5].1[1].key, SettingsSectionKey::Updates);
    }

    #[test]
    fn overview_theme_and_device_summaries_ignore_stale_quick_setup_suffixes() {
        let mut model = SettingsPageModel::default();
        // Even when quick_setup.theme_name still carries "· 跟随系统",
        // overview_theme_summary derives the mode suffix from appearance.theme_mode.
        model.quick_setup.theme_name = "默认主题 · 跟随系统".into();
        model.appearance.theme_mode = "dark".into();
        assert_eq!(overview_theme_summary(&model), "默认主题 · 深色");
        model.appearance.theme_mode = "pureWhite".into();
        assert_eq!(overview_theme_summary(&model), "默认主题 · 浅色");
        // Theme names containing '·' outside the mode suffix are preserved.
        model.quick_setup.theme_name = "Midnight · Edition".into();
        assert_eq!(overview_theme_summary(&model), "Midnight · Edition · 浅色");

        // Aligned default device summary & fallback behavior.
        model.playback.device = "auto".into();
        assert_eq!(overview_device_summary(&model), "跟随系统默认设备");
        model.playback.device = "wasapi-dac-1".into();
        model.playback.devices.clear();
        model.quick_setup.device_name = "跟随系统默认设备".into();
        assert_eq!(overview_device_summary(&model), "wasapi-dac-1");
        model.quick_setup.device_name = "Topping D90".into();
        assert_eq!(overview_device_summary(&model), "Topping D90");
    }
}
