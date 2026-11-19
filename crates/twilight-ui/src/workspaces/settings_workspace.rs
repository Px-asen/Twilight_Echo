//! Native GPUI Settings Workspace:
//! - [`SettingsSectionKey`]: All 12 canonical sections (`overview`..`updates`) + all 6
//!   [`LegacySettingsSection`] aliases (`dsp`, `cache`, `performance`, `desktopLyrics`, `shortcuts`, `about`).
//! - [`SettingsQuickSetup`]: Collapsible onboarding banner with quick jumps to Folders / Audio / Theme.
//! - [`BridgeOutputPanel`]: Core <-> Bridge output switching (`local` | `bridge`), peer invitation
//!   pairing (`twilight-bridge://`), host mode with `44.1..=192 kHz` rate selector, and signal chain.
//! - [`PluginSettingsFormView`]: Strict schema-enforced dynamic plugin `settings-form` renderer
//!   (`MAX_PLUGIN_SETTINGS_FIELDS = 40`, `MAX_PLUGIN_SETTINGS_OPTIONS = 30`, 8 field types).
//! - [`SettingsPageView`]: Complete sidebar + search + 12-section native GPUI settings view.

use super::{
    WorkspacePalette, badge_pill, labeled_select_row, labeled_slider_row, labeled_switch_row,
    section_heading, workspace_card, workspace_palette,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSwitch,
    BohrSwitchSize, SearchField, SelectOption,
};
use crate::hsla_from_rgb_u8;
use crate::icons::{ThemeIcon, ui_svg_icon, ui_svgs};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use twilight_theme::ThemeIconSlot;

pub const MAX_PLUGIN_SETTINGS_FIELDS: usize = 40;
pub const MAX_PLUGIN_SETTINGS_OPTIONS: usize = 30;
pub const MAX_PLUGIN_SETTINGS_VALUE_LEN: usize = 4096;
pub const BRIDGE_HOST_SAMPLE_RATES: &[u32] = &[44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// All 12 canonical settings sections (`SectionKey` in `src/renderer/src/components/settings-page/types.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsSectionKey {
    #[default]
    Overview,
    General,
    Appearance,
    Interface,
    Lyrics,
    Playback,
    Library,
    Storage,
    Connections,
    Hotkeys,
    System,
    Updates,
}

/// Grouping inside the Settings sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSectionGroup {
    Start,
    Interface,
    Sound,
    Library,
    Connect,
    System,
}

/// Metadata entry matching `SettingsSectionInfo` in `types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsSectionInfo {
    pub key: SettingsSectionKey,
    pub id_str: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub group: SettingsSectionGroup,
    pub keywords: &'static str,
    pub icon: ThemeIconSlot,
}

/// Complete list of all 12 canonical settings sections.
pub const ALL_SETTINGS_SECTIONS: &[SettingsSectionInfo] = &[
    SettingsSectionInfo {
        key: SettingsSectionKey::Overview,
        id_str: "overview",
        label: "概览",
        description: "一眼看清当前状态，常用开关和全部设置都从这里出发。",
        group: SettingsSectionGroup::Start,
        keywords: "overview summary quick setup home",
        icon: ThemeIconSlot::NavigationHome,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::General,
        id_str: "general",
        label: "通用",
        description: "语言、启动方式、关闭窗口行为与日常操作习惯。",
        group: SettingsSectionGroup::Start,
        keywords: "general language launch login tray",
        icon: ThemeIconSlot::NavigationSettings,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Appearance,
        id_str: "appearance",
        label: "外观",
        description: "主题与配色、背景材质、字体与界面密度。",
        group: SettingsSectionGroup::Interface,
        keywords: "appearance theme palette font density material glass",
        icon: ThemeIconSlot::NavigationAppearance,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Interface,
        id_str: "interface",
        label: "播放器界面",
        description: "播放条的形态、显示方式与按钮编排，以及迷你播放器。",
        group: SettingsSectionGroup::Interface,
        keywords: "interface player bar mini player layout",
        icon: ThemeIconSlot::NavigationLayers,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Lyrics,
        id_str: "lyrics",
        label: "歌词",
        description: "歌词来源、播放页歌词样式与桌面歌词。",
        group: SettingsSectionGroup::Interface,
        keywords: "lyrics amll translation desktop lyrics ttml",
        icon: ThemeIconSlot::PlaybackQueue,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Playback,
        id_str: "playback",
        label: "播放与音效",
        description: "播放习惯、输出设备、音频引擎与 DSP 声音处理。",
        group: SettingsSectionGroup::Sound,
        keywords: "playback dsp audio engine device wasapi crossfeed eq",
        icon: ThemeIconSlot::PlaybackVolume,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Library,
        id_str: "library",
        label: "媒体库",
        description: "扫描文件夹、实时监控、歌曲资料补全与媒体库维护。",
        group: SettingsSectionGroup::Library,
        keywords: "library folders scan watch metadata musicbrainz",
        icon: ThemeIconSlot::LibraryFolder,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Storage,
        id_str: "storage",
        label: "下载与缓存",
        description: "下载位置与文件命名，缓存目录、缓存类型与空间清理。",
        group: SettingsSectionGroup::Library,
        keywords: "storage cache download naming cleanup",
        icon: ThemeIconSlot::NavigationCloud,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Connections,
        id_str: "connections",
        label: "连接与集成",
        description: "系统媒体控制、网易云账号、远程控制与网络代理。",
        group: SettingsSectionGroup::Connect,
        keywords: "connections smtc bridge proxy netease remote",
        icon: ThemeIconSlot::NavigationNetwork,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Hotkeys,
        id_str: "hotkeys",
        label: "快捷键",
        description: "应用内快捷键、全局组合键与系统媒体键。",
        group: SettingsSectionGroup::Connect,
        keywords: "hotkeys shortcut keybind global media keys",
        icon: ThemeIconSlot::NavigationFavorite,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::System,
        id_str: "system",
        label: "系统与维护",
        description: "运行性能、日志诊断、备份恢复、插件与开发者选项。",
        group: SettingsSectionGroup::System,
        keywords: "system performance hardware acceleration backup diagnostics plugins",
        icon: ThemeIconSlot::NavigationPlugin,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Updates,
        id_str: "updates",
        label: "关于",
        description: "版本信息、软件更新与项目支持。",
        group: SettingsSectionGroup::System,
        keywords: "about version updates release",
        icon: ThemeIconSlot::NavigationNotification,
    },
];

impl SettingsSectionKey {
    pub fn info(self) -> &'static SettingsSectionInfo {
        ALL_SETTINGS_SECTIONS
            .iter()
            .find(|s| s.key == self)
            .unwrap_or(&ALL_SETTINGS_SECTIONS[0])
    }

    pub fn from_canonical_id(id: &str) -> Option<Self> {
        ALL_SETTINGS_SECTIONS
            .iter()
            .find(|s| s.id_str == id)
            .map(|s| s.key)
    }
}

/// All 6 legacy settings aliases (`LEGACY_SETTINGS_TARGETS` in `types.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegacySettingsSection {
    Dsp,
    Cache,
    Performance,
    DesktopLyrics,
    Shortcuts,
    About,
}

/// Legacy target resolution tuples (`legacy_id`, `canonical_section`, `anchor`).
pub const LEGACY_SETTINGS_TARGETS: &[(&str, SettingsSectionKey, &str)] = &[
    ("dsp", SettingsSectionKey::Playback, "dsp"),
    ("cache", SettingsSectionKey::Storage, "cache"),
    (
        "performance",
        SettingsSectionKey::System,
        "setting-hardware-acceleration",
    ),
    ("desktopLyrics", SettingsSectionKey::Lyrics, "desktopLyrics"),
    ("shortcuts", SettingsSectionKey::Hotkeys, "shortcuts"),
    ("about", SettingsSectionKey::Updates, "about"),
];

/// Resolves any canonical section ID OR one of the 6 legacy aliases into `(SettingsSectionKey, Option<anchor>)`.
/// Unknown inputs gracefully fall back to `(SettingsSectionKey::Overview, None)`.
pub fn normalize_settings_section(raw: &str) -> (SettingsSectionKey, Option<&'static str>) {
    for &(legacy, target, anchor) in LEGACY_SETTINGS_TARGETS {
        if legacy == raw {
            return (target, Some(anchor));
        }
    }
    if let Some(key) = SettingsSectionKey::from_canonical_id(raw) {
        return (key, None);
    }
    (SettingsSectionKey::Overview, None)
}

/// Searchable setting index entry across all 12 sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsSearchItem {
    pub id: &'static str,
    pub section: SettingsSectionKey,
    pub title: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
}

pub const DEFAULT_SETTINGS_SEARCH_ITEMS: &[SettingsSearchItem] = &[
    SettingsSearchItem {
        id: "launch-at-login",
        section: SettingsSectionKey::General,
        title: "开机自动启动",
        description: "系统登录后自动托盘启动 Twilight Echo",
        keywords: "autostart startup login",
    },
    SettingsSearchItem {
        id: "color-mode",
        section: SettingsSectionKey::Appearance,
        title: "外观色调与封面随动配色",
        description: "切换浅色/深色基调、自适应封面 Accent 与液态玻璃",
        keywords: "theme dark light cover accent glass",
    },
    SettingsSearchItem {
        id: "player-bar-mode",
        section: SettingsSectionKey::Interface,
        title: "底部播放栏形态",
        description: "悬浮标准栏 (80px / 底边距 22px)、迷你条或紧凑模式",
        keywords: "playerbar floating mini compact",
    },
    SettingsSearchItem {
        id: "desktopLyrics",
        section: SettingsSectionKey::Lyrics,
        title: "桌面歌词与 AMLL 物理动效",
        description: "逐字卡拉OK扫色、弹簧物理与多行译文排版",
        keywords: "desktop lyrics amll karaoke spring ttml",
    },
    SettingsSearchItem {
        id: "audio-device",
        section: SettingsSectionKey::Playback,
        title: "音频输出设备与独占模式",
        description: "WASAPI Exclusive / Shared 与硬件直通输出",
        keywords: "audio device wasapi exclusive dac",
    },
    SettingsSearchItem {
        id: "dsp",
        section: SettingsSectionKey::Playback,
        title: "DSP 机架与 OutputStage",
        description: "32段均衡器、OPRA 耳机校正、卷积 IR、VST3 与重采样",
        keywords: "dsp eq equalizer opra convolver vst3 src",
    },
    SettingsSearchItem {
        id: "library-folders",
        section: SettingsSectionKey::Library,
        title: "本地音乐文件夹扫描",
        description: "管理媒体库监控目录与增量文件监听",
        keywords: "folders scan music library local",
    },
    SettingsSearchItem {
        id: "cache",
        section: SettingsSectionKey::Storage,
        title: "流媒体缓存与容量上限",
        description: "控制封面缓存、音频分块缓存路径与一键清理",
        keywords: "cache storage disk download cleanup",
    },
    SettingsSearchItem {
        id: "bridge-output",
        section: SettingsSectionKey::Connections,
        title: "Core 与输出桥 (Bridge)",
        description: "在局域网或加密通道中分离控制台与高保真接收端点",
        keywords: "bridge remote core zone output",
    },
    SettingsSearchItem {
        id: "shortcuts",
        section: SettingsSectionKey::Hotkeys,
        title: "全局与媒体快捷键",
        description: "注册系统媒体键、播放暂停、切歌与音量热键",
        keywords: "hotkeys shortcut keybind global",
    },
    SettingsSearchItem {
        id: "setting-hardware-acceleration",
        section: SettingsSectionKey::System,
        title: "GPU 硬件加速与 DX11 渲染",
        description: "启用 Direct3D 11 液态玻璃、流光着色器与诊断导出",
        keywords: "performance gpu dx11 hardware acceleration logs",
    },
    SettingsSearchItem {
        id: "about",
        section: SettingsSectionKey::Updates,
        title: "版本与更新检查",
        description: "查看 Twilight Echo GPUI 原生引擎版本与校验更新",
        keywords: "about version update release",
    },
];

/// Filters searchable items across all 12 sections (`SettingsPage` search box).
pub fn search_settings_items(query: &str) -> Vec<&'static SettingsSearchItem> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    DEFAULT_SETTINGS_SEARCH_ITEMS
        .iter()
        .filter(|item| {
            let sec = item.section.info();
            item.title.to_ascii_lowercase().contains(&needle)
                || item.description.to_ascii_lowercase().contains(&needle)
                || item.keywords.to_ascii_lowercase().contains(&needle)
                || sec.label.to_ascii_lowercase().contains(&needle)
        })
        .collect()
}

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
            device_name: "默认系统输出设备".into(),
            theme_name: "Twilight Echo Default".into(),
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
            style: StyleRefinement::default(),
        }
    }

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
        let pal = workspace_palette(cx);
        let on_tog = self.actions.on_toggle_open.clone();
        let next_open = !self.model.open;

        let mut card = workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(section_heading(
                    "快速配置",
                    "按需要调整，默认配置即可开始听歌。",
                    &pal,
                ))
                .child(
                    BohrButton::new(
                        format!("{}-tog", self.id),
                        if self.model.open { "收起" } else { "展开" },
                    )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .icon(if self.model.open {
                        ThemeIconSlot::NavigationCollapse
                    } else {
                        ThemeIconSlot::NavigationExpand
                    })
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(next_open, w, a);
                        }
                    }),
                ),
        );

        if self.model.open {
            let cards = [
                (
                    "library-folders",
                    "添加本地音乐",
                    format!("已添加 {} 个文件夹", self.model.folder_count),
                    ThemeIconSlot::LibraryFolder,
                ),
                (
                    "audio-device",
                    "选择声音输出",
                    self.model.device_name.clone(),
                    ThemeIconSlot::PlaybackVolume,
                ),
                (
                    "color-mode",
                    "调整主题",
                    self.model.theme_name.clone(),
                    ThemeIconSlot::NavigationAppearance,
                ),
            ];
            let mut row = div().flex().flex_wrap().gap(px(8.0));
            for (target, title, sub, icon) in cards {
                let on_nav = self.actions.on_navigate.clone();
                row = row.child(
                    div().flex_1().min_w(px(200.0)).child(
                        BohrButton::new(
                            format!("{}-q-{target}", self.id),
                            format!("{title} · {sub}"),
                        )
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .icon(icon)
                        .full_width(true)
                        .justify_start(true)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_nav {
                                cb(target, w, a);
                            }
                        }),
                    ),
                );
            }
            card = card.child(row);
        }

        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

/// View-model driving [`BridgeOutputPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeOutputModel {
    pub manage: bool,
    pub supported: bool,
    pub hosting: bool,
    pub receiving: bool,
    pub selected_output_id: String,
    pub bridge_available: bool,
    pub bridge_connected: bool,
    pub bridge_name: String,
    pub group_id: Option<String>,
    pub invitation: String,
    pub peer_input: String,
    pub host_sample_rate_hz: u32,
    pub signal_chain_summary: String,
    pub error: String,
    pub notice: String,
    pub busy: bool,
    pub sample_rate_open: bool,
}

impl Default for BridgeOutputModel {
    fn default() -> Self {
        Self {
            manage: true,
            supported: true,
            hosting: false,
            receiving: false,
            selected_output_id: "local".into(),
            bridge_available: true,
            bridge_connected: false,
            bridge_name: "远程输出桥 (Bridge)".into(),
            group_id: None,
            invitation: String::new(),
            peer_input: String::new(),
            host_sample_rate_hz: 48_000,
            signal_chain_summary: "Core → 本机输出".into(),
            error: String::new(),
            notice: String::new(),
            busy: false,
            sample_rate_open: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct BridgeOutputActions {
    pub on_select_output: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_peer_input: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_connect_peer: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_set_host_sample_rate: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_toggle_rate_open: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_toggle_host: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_copy_invitation: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
}

/// Core & Output Bridge control panel (`BridgeOutputPanel.vue`).
#[derive(IntoElement)]
pub struct BridgeOutputPanel {
    id: ElementId,
    model: BridgeOutputModel,
    actions: BridgeOutputActions,
    style: StyleRefinement,
}

impl BridgeOutputPanel {
    pub fn new(id: impl Into<ElementId>, model: BridgeOutputModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: BridgeOutputActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: BridgeOutputActions) -> Self {
        self.actions = actions;
        self
    }
}

impl Styled for BridgeOutputPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BridgeOutputPanel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let m = &self.model;
        let state_label = if m.hosting {
            if m.receiving {
                "正在接收"
            } else {
                "等待 Core"
            }
        } else if m.selected_output_id == "bridge" {
            if m.bridge_connected {
                "已连接"
            } else {
                "连接中断"
            }
        } else {
            "本机输出"
        };
        let live =
            (m.hosting && m.receiving) || (m.selected_output_id == "bridge" && m.bridge_connected);

        let mut card = workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    "Core 与输出桥",
                    if m.hosting {
                        "接收模式 · 本机 DSP 不叠加处理"
                    } else {
                        "主会话 · 选择声音的出口"
                    },
                    &pal,
                ))
                .child(badge_pill(
                    state_label,
                    if live { pal.success } else { pal.fg_muted },
                    if live {
                        pal.success.opacity(0.16)
                    } else {
                        pal.hover_bg
                    },
                )),
        );

        if !m.supported {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.warning)
                    .child("当前原生引擎不含输出桥；请重新构建或更新桌面端。"),
            );
        }

        if !m.hosting {
            let on_sel_local = self.actions.on_select_output.clone();
            let on_sel_bridge = self.actions.on_select_output.clone();
            let is_local = m.selected_output_id == "local";
            let is_bridge = m.selected_output_id == "bridge";
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new(format!("{}-out-local", self.id), "本机音频输出")
                            .variant(if is_local {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationHome)
                            .disabled(m.busy || m.group_id.is_some())
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_sel_local {
                                    cb("local".into(), w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-out-bridge", self.id),
                            if !m.bridge_connected {
                                format!("{} · 重新连接", m.bridge_name)
                            } else {
                                m.bridge_name.clone()
                            },
                        )
                        .variant(if is_bridge {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .icon(ThemeIconSlot::NavigationNetwork)
                        .disabled(m.busy || !m.bridge_available)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_sel_bridge {
                                cb("bridge".into(), w, a);
                            }
                        }),
                    ),
            );
        }

        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(format!("信号链: {}", m.signal_chain_summary)),
        );

        if m.manage && m.supported {
            if !m.hosting {
                let on_peer = self.actions.on_peer_input.clone();
                let on_conn = self.actions.on_connect_peer.clone();
                let peer_val = m.peer_input.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new(format!("{}-peer-in", self.id), m.peer_input.clone())
                                .placeholder("twilight-bridge://...")
                                .masked(true)
                                .disabled(m.busy)
                                .flex_1()
                                .on_change(move |v, w, a| {
                                    if let Some(cb) = &on_peer {
                                        cb(v, w, a);
                                    }
                                }),
                        )
                        .child(
                            BohrButton::new(format!("{}-peer-conn", self.id), "连接并选择")
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .disabled(m.busy || m.peer_input.trim().is_empty())
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_conn {
                                        cb(peer_val.clone(), w, a);
                                    }
                                }),
                        ),
                );
            }

            let rate_opts: Vec<SelectOption> = BRIDGE_HOST_SAMPLE_RATES
                .iter()
                .map(|&r| SelectOption::new(r.to_string(), format!("{:.1} kHz", r as f64 / 1000.0)))
                .collect();
            let on_tog_rate = self.actions.on_toggle_rate_open.clone();
            let on_sel_rate = self.actions.on_set_host_sample_rate.clone();
            let on_tog_host = self.actions.on_toggle_host.clone();
            let on_copy = self.actions.on_copy_invitation.clone();
            let inv_copy = m.invitation.clone();

            let mut host_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.fg)
                        .child("允许此电脑作为输出桥接收端"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            BohrSelect::new(
                                format!("{}-host-rate", self.id),
                                m.host_sample_rate_hz.to_string(),
                                rate_opts,
                            )
                            .open(m.sample_rate_open)
                            .disabled(m.busy || m.hosting)
                            .w(px(110.0))
                            .on_toggle(move |o, w, a| {
                                if let Some(cb) = &on_tog_rate {
                                    cb(o, w, a);
                                }
                            })
                            .on_select(move |val, w, a| {
                                if let (Ok(rate), Some(cb)) = (val.parse::<u32>(), &on_sel_rate) {
                                    cb(rate, w, a);
                                }
                            }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-host-btn", self.id),
                                if m.hosting {
                                    "关闭并撤销"
                                } else {
                                    "开启接收"
                                },
                            )
                            .variant(if m.hosting {
                                BohrButtonVariant::Danger
                            } else {
                                BohrButtonVariant::Primary
                            })
                            .size(BohrButtonSize::Sm)
                            .disabled(m.busy || m.selected_output_id == "bridge")
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tog_host {
                                    cb(w, a);
                                }
                            }),
                        ),
                );
            if m.hosting && !m.invitation.is_empty() {
                host_row = host_row.child(
                    BohrButton::new(format!("{}-copy-inv", self.id), "复制邀请令牌")
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_copy {
                                cb(inv_copy.clone(), w, a);
                            }
                        }),
                );
            }
            card = card.child(host_row);
        }

        if !m.error.is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.danger)
                    .child(m.error.clone()),
            );
        } else if !m.notice.is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.success)
                    .child(m.notice.clone()),
            );
        }

        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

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
            "password" => Some(Self::Password),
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
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items.iter().take(MAX_PLUGIN_SETTINGS_FIELDS) {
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
            .get("section")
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
        };

        let raw_val = obj.get("value");
        match kind {
            PluginFieldKind::Button => {
                out.push(field);
            }
            PluginFieldKind::Select => {
                let mut opts = Vec::new();
                if let Some(arr) = obj.get("options").and_then(|v| v.as_array()) {
                    for o in arr.iter().take(MAX_PLUGIN_SETTINGS_OPTIONS) {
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
    pub fields: Vec<PluginSettingsField>,
    pub open_select_key: Option<String>,
}

#[derive(Clone, Default)]
pub struct PluginSettingsFormActions {
    pub on_change_field: Option<Rc<dyn Fn(String, String, String, &mut Window, &mut App)>>,
    pub on_button_action: Option<Rc<dyn Fn(String, String, String, &mut Window, &mut App)>>,
    pub on_toggle_select: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
}

/// GPUI dynamic renderer for validated plugin `settings-form` panels.
#[derive(IntoElement)]
pub struct PluginSettingsFormView {
    id: ElementId,
    model: PluginSettingsFormModel,
    actions: PluginSettingsFormActions,
    style: StyleRefinement,
}

impl PluginSettingsFormView {
    pub fn new(id: impl Into<ElementId>, model: PluginSettingsFormModel) -> Self {
        Self {
            id: id.into(),
            model,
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

impl RenderOnce for PluginSettingsFormView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let mut card = workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    self.model.title.clone(),
                    format!("扩展来源: {}", self.model.plugin_name),
                    &pal,
                ))
                .child(badge_pill(
                    format!("{} 个配置项", self.model.fields.len()),
                    pal.primary,
                    pal.primary_soft,
                )),
        );

        let mut last_sec = String::new();
        for field in &self.model.fields {
            if field.section != last_sec {
                last_sec = field.section.clone();
                card = card.child(
                    div()
                        .pt(px(6.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.primary)
                        .child(last_sec.clone()),
                );
            }

            let pid = self.model.plugin_id.clone();
            let fkey = field.key.clone();
            let on_chg = self.actions.on_change_field.clone();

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
                    let cmd = field.command.clone();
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
                        "输入新密钥（不会回显已保存凭据）".to_string()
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

        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

/// Unified view-model driving [`SettingsPageView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPageModel {
    pub active_section: SettingsSectionKey,
    pub active_anchor: Option<String>,
    pub search_query: String,
    pub quick_setup: SettingsQuickSetupModel,
    pub bridge: BridgeOutputModel,
    pub plugin_forms: Vec<PluginSettingsFormModel>,
    pub language: String,
    pub launch_at_login: bool,
    pub close_to_tray: bool,
    pub use_cover_theme: bool,
    pub window_transparency: bool,
    pub compact_density: bool,
    pub player_bar_mode: String,
    pub desktop_lyrics_enabled: bool,
    pub amll_spring_enabled: bool,
    pub audio_device_name: String,
    pub wasapi_exclusive: bool,
    pub replay_gain_mode: String,
    pub crossfade_seconds: f64,
    pub cache_limit_mb: f64,
    pub smtc_enabled: bool,
    pub hardware_acceleration: bool,
    pub app_version: String,
}

impl Default for SettingsPageModel {
    fn default() -> Self {
        Self {
            active_section: SettingsSectionKey::Overview,
            active_anchor: None,
            search_query: String::new(),
            quick_setup: SettingsQuickSetupModel::default(),
            bridge: BridgeOutputModel::default(),
            plugin_forms: Vec::new(),
            language: "zh-CN".into(),
            launch_at_login: false,
            close_to_tray: true,
            use_cover_theme: false,
            window_transparency: true,
            compact_density: false,
            player_bar_mode: "floating".into(),
            desktop_lyrics_enabled: false,
            amll_spring_enabled: true,
            audio_device_name: "默认输出设备".into(),
            wasapi_exclusive: false,
            replay_gain_mode: "off".into(),
            crossfade_seconds: 0.0,
            cache_limit_mb: 2048.0,
            smtc_enabled: true,
            hardware_acceleration: true,
            app_version: "2.0.0-gpui".into(),
        }
    }
}

#[derive(Clone, Default)]
pub struct SettingsPageActions {
    pub on_select_section:
        Option<Rc<dyn Fn(SettingsSectionKey, Option<String>, &mut Window, &mut App)>>,
    pub on_search_change: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_bool: Option<Rc<dyn Fn(&'static str, bool, &mut Window, &mut App)>>,
    pub on_set_number: Option<Rc<dyn Fn(&'static str, f64, &mut Window, &mut App)>>,
    pub on_reset_group: Option<Rc<dyn Fn(&'static str, &mut Window, &mut App)>>,
    pub on_open_dsp_rack: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub quick_setup: SettingsQuickSetupActions,
    pub bridge: BridgeOutputActions,
    pub plugin_forms: PluginSettingsFormActions,
}

/// Complete GPUI Settings Page covering all 12 canonical sections, search, quick-setup,
/// Bridge Output, and dynamic Plugin `settings-form` panels.
#[derive(IntoElement)]
pub struct SettingsPageView {
    id: ElementId,
    model: SettingsPageModel,
    actions: SettingsPageActions,
    style: StyleRefinement,
}

impl SettingsPageView {
    pub fn new(id: impl Into<ElementId>, model: SettingsPageModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: SettingsPageActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: SettingsPageActions) -> Self {
        self.actions = actions;
        self
    }

    fn bool_toggle(
        &self,
        pal: &WorkspacePalette,
        key: &'static str,
        title: &str,
        sub: &str,
        checked: bool,
    ) -> gpui::Div {
        let on_t = self.actions.on_toggle_bool.clone();
        labeled_switch_row(
            format!("{}-b-{key}", self.id),
            title.to_string(),
            sub.to_string(),
            checked,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_t {
                    cb(key, v, w, a);
                }
            },
            pal,
        )
    }

    fn render_active_section(&self, pal: &WorkspacePalette) -> gpui::Div {
        let m = &self.model;
        let matches = search_settings_items(&m.search_query);
        if !m.search_query.trim().is_empty() {
            let mut res =
                workspace_card(format!("{}-search-res", self.id), pal).child(section_heading(
                    format!("设置检索结果 ({} 项)", matches.len()),
                    format!("关键词: \"{}\"", m.search_query.trim()),
                    pal,
                ));
            for item in matches {
                let sec = item.section;
                let anchor = item.id.to_string();
                let on_sel = self.actions.on_select_section.clone();
                res = res.child(
                    BohrButton::new(
                        format!("{}-sr-{}", self.id, item.id),
                        format!(
                            "[{}] {} — {}",
                            sec.info().label,
                            item.title,
                            item.description
                        ),
                    )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .full_width(true)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(sec, Some(anchor.clone()), w, a);
                        }
                    }),
                );
            }
            return res;
        }

        let sec_info = m.active_section.info();
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a12)
        };
        let card_bg = if dark {
            rgba(0xffffff05)
        } else {
            rgba(0xffffffe8)
        };
        let inner_bg = if dark {
            rgba(0xffffff04)
        } else {
            rgba(0x0f172a04)
        };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };

        let mut pane = div().flex().flex_col().gap(px(16.0)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(sec_info.label),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(sec_info.description),
                ),
        );

        match m.active_section {
            SettingsSectionKey::Overview => {
                let summary_tile = |id: String,
                                    slot: ThemeIconSlot,
                                    tint_bg: gpui::Rgba,
                                    tint_fg: gpui::Rgba,
                                    eyebrow: &'static str,
                                    title: String,
                                    sub: String,
                                    target_sec: SettingsSectionKey,
                                    on_nav: Option<
                    Rc<dyn Fn(SettingsSectionKey, Option<String>, &mut Window, &mut App)>,
                >| {
                    div()
                        .id(ElementId::Name(SharedString::from(id)))
                        .flex_1()
                        .px(px(18.0))
                        .py(px(16.0))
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
                        .hover(|s| s.border_color(rgba(0x3b82f655)))
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_nav {
                                cb(target_sec, None, w, a);
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .size(px(34.0))
                                        .rounded(px(10.0))
                                        .bg(tint_bg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(ThemeIcon::new(slot).size(px(16.0)).color(tint_fg)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child(eyebrow),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(title),
                                        )
                                        .child(
                                            div().text_size(px(11.5)).text_color(muted).child(sub),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(13.0)).text_color(muted).child("›"))
                };

                let on_sel1 = self.actions.on_select_section.clone();
                let on_sel2 = self.actions.on_select_section.clone();
                let on_sel3 = self.actions.on_select_section.clone();
                let on_sel4 = self.actions.on_select_section.clone();
                let on_sel_gen = self.actions.on_select_section.clone();
                let on_tog_lyr = self.actions.on_toggle_bool.clone();
                let on_tog_dsp = self.actions.on_toggle_bool.clone();
                let on_tog_tray = self.actions.on_toggle_bool.clone();
                let on_open_dsp = self.actions.on_open_dsp_rack.clone();
                let close_tray_next = !m.close_to_tray;

                let mode_str = if dark { "深色" } else { "浅色" };
                let folder_cnt = m.quick_setup.folder_count.max(1);
                let control_row = |title: &'static str, sub: &'static str, right: AnyElement| {
                    div()
                        .w_full()
                        .py(px(15.0))
                        .border_b_1()
                        .border_color(border_c)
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
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(title),
                                )
                                .child(div().text_size(px(11.5)).text_color(muted).child(sub)),
                        )
                        .child(right)
                };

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
                        .gap(px(22.0))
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
                                            ThemeIconSlot::NavigationAppearance,
                                            rgba(0xf9731624),
                                            rgb(0xfb923c),
                                            "外观与主题",
                                            format!("默认主题 · {mode_str}"),
                                            format!(
                                                "封面取色{} · {}",
                                                if m.use_cover_theme { "已开启" } else { "已关闭" },
                                                if m.compact_density { "紧凑密度" } else { "标准密度" }
                                            ),
                                            SettingsSectionKey::Appearance,
                                            on_sel1,
                                        ))
                                        .child(summary_tile(
                                            format!("{}-ov-snd", self.id),
                                            ThemeIconSlot::PlaybackVolume,
                                            rgba(0xef444424),
                                            rgb(0xf87171),
                                            "声音与输出",
                                            "系统默认".into(),
                                            "系统音频输出 · DSP 直通".into(),
                                            SettingsSectionKey::Playback,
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
                                            ThemeIconSlot::LibraryFolder,
                                            rgba(0x3b82f624),
                                            rgb(0x60a5fa),
                                            "媒体库与缓存",
                                            format!("已添加 {folder_cnt} 个音乐文件夹"),
                                            "实时监控已开启 · 缓存 24.6 KB".into(),
                                            SettingsSectionKey::Library,
                                            on_sel3,
                                        ))
                                        .child(summary_tile(
                                            format!("{}-ov-ver", self.id),
                                            ThemeIconSlot::NavigationNotification,
                                            rgba(0x0ea5e924),
                                            rgb(0x38bdf8),
                                            "版本与控制",
                                            format!("Twilight Echo v{}", m.app_version),
                                            format!(
                                                "全局快捷键已关闭 · 系统媒体控制{}",
                                                if m.smtc_enabled { "已开启" } else { "已关闭" }
                                            ),
                                            SettingsSectionKey::Updates,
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
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("常用控制"),
                                )
                                .child(control_row(
                                    "色彩模式",
                                    "快速切换浅色、深色或跟随系统外观。",
                                    div()
                                        .flex()
                                        .flex_row()
                                        .p(px(3.0))
                                        .rounded(px(9.0))
                                        .bg(inner_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .child("系统"),
                                        )
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(6.0))
                                                .bg(if !dark {
                                                    rgba(0x0f172a14)
                                                } else {
                                                    rgba(0x00000000)
                                                })
                                                .text_size(px(11.5))
                                                .text_color(if !dark { ink } else { muted })
                                                .child("浅色"),
                                        )
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(6.0))
                                                .bg(if dark {
                                                    rgba(0xffffff12)
                                                } else {
                                                    rgba(0x00000000)
                                                })
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(if dark { ink } else { muted })
                                                .child("深色"),
                                        )
                                        .into_any_element(),
                                ))
                                .child(control_row(
                                    "桌面歌词",
                                    "在桌面悬浮显示当前播放歌曲的同步歌词。",
                                    div()
                                        .child(
                                            BohrSwitch::new(
                                                format!("{}-ov-dlyr", self.id),
                                                m.desktop_lyrics_enabled,
                                            )
                                            .size(BohrSwitchSize::Md)
                                            .on_toggle(move |v, w, a| {
                                                if let Some(cb) = &on_tog_lyr {
                                                    cb("desktopLyrics", v, w, a);
                                                }
                                            }),
                                        )
                                        .into_any_element(),
                                ))
                                .child(control_row(
                                    "DSP 声音处理",
                                    "启用均衡器、响度归一化、交叉馈送与脉冲响应卷积。",
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-ov-open-eq",
                                                    self.id
                                                ))))
                                                .px(px(14.0))
                                                .py(px(6.0))
                                                .rounded_full()
                                                .bg(rgba(0xffffff0c))
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_open_dsp {
                                                        cb(w, a);
                                                    }
                                                })
                                                .child("打开均衡器"),
                                        )
                                        .child(
                                            BohrSwitch::new(
                                                format!("{}-ov-dsp", self.id),
                                                m.wasapi_exclusive,
                                            )
                                            .size(BohrSwitchSize::Md)
                                            .on_toggle(move |v, w, a| {
                                                if let Some(cb) = &on_tog_dsp {
                                                    cb("wasapiExclusive", v, w, a);
                                                }
                                            }),
                                        )
                                        .into_any_element(),
                                ))
                                .child(control_row(
                                    "关闭主窗口时",
                                    "选择点击窗口关闭按钮后的默认行为。",
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-ov-close-act",
                                            self.id
                                        ))))
                                        .w(px(184.0))
                                        .px(px(12.0))
                                        .py(px(7.0))
                                        .rounded(px(9.0))
                                        .bg(inner_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(12.0))
                                        .text_color(ink)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_tog_tray {
                                                cb("closeToTray", close_tray_next, w, a);
                                            }
                                        })
                                        .child(if m.close_to_tray {
                                            "最小化到系统托盘"
                                        } else {
                                            "直接退出应用"
                                        })
                                        .child(div().text_size(px(11.0)).text_color(muted).child("⌄"))
                                        .into_any_element(),
                                )),
                        )
                        // 全部设置
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("全部设置"),
                                )
                                .child(div().text_size(px(11.5)).text_color(muted).child("常规"))
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-ov-all-gen",
                                            self.id
                                        ))))
                                        .w(px(360.0))
                                        .px(px(16.0))
                                        .py(px(14.0))
                                        .rounded(px(12.0))
                                        .bg(inner_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_sel_gen {
                                                cb(SettingsSectionKey::General, None, w, a);
                                            }
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(12.0))
                                                .child(
                                                    div()
                                                        .size(px(32.0))
                                                        .rounded(px(8.0))
                                                        .bg(rgba(0xffffff0a))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            ThemeIcon::new(
                                                                ThemeIconSlot::NavigationSettings,
                                                            )
                                                            .size(px(15.0))
                                                            .color(muted),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(ink)
                                                                .child("通用"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(muted)
                                                                .child("语言、启动方式、关闭窗口行为与日常操作习惯。"),
                                                        ),
                                                ),
                                        )
                                        .child(div().text_size(px(13.0)).text_color(muted).child("›")),
                                ),
                        ),
                );
            }
            SettingsSectionKey::General => {
                let on_tog_login = self.actions.on_toggle_bool.clone();
                let on_tog_tray = self.actions.on_toggle_bool.clone();
                let tray_next = !m.close_to_tray;
                let row_item = |title: &'static str,
                                sub: &'static str,
                                right: AnyElement,
                                has_border: bool| {
                    div()
                        .w_full()
                        .py(px(16.0))
                        .when(has_border, |this| this.border_b_1().border_color(border_c))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(18.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(17.0))
                                        .text_color(muted)
                                        .child(sub),
                                ),
                        )
                        .child(right)
                };
                let seg_pill = |icon: &'static [u8], lbl: &'static str, active: bool| {
                    div()
                        .px(px(11.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .bg(if active {
                            rgba(0xffffff16)
                        } else {
                            rgba(0x00000000)
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { ink } else { muted })
                        .child(ui_svg_icon(
                            icon,
                            px(12.5),
                            if active { ink } else { muted },
                        ))
                        .child(lbl)
                };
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
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("操作习惯"),
                        )
                        .child(row_item(
                            "歌曲列表播放方式",
                            "选择普通左键单击还是双击播放；右键始终只打开菜单，不改变选中状态。",
                            div()
                                .p(px(3.0))
                                .rounded(px(10.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .gap(px(2.0))
                                .child(seg_pill(ui_svgs::BOLT, "单击播放", true))
                                .child(seg_pill(ui_svgs::LAYERS_CARD, "双击播放", false))
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .pt(px(12.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("启动与窗口"),
                        )
                        .child(row_item(
                            "首页内容模式",
                            "选择首页展示本地音乐为主还是流媒体为主的内容；自动模式下无本地音乐时显示流媒体首页。",
                            div()
                                .p(px(3.0))
                                .rounded(px(10.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .gap(px(2.0))
                                .child(seg_pill(ui_svgs::SPARKLES, "自动", true))
                                .child(seg_pill(ui_svgs::FOLDER_PLUS, "本地音乐为主", false))
                                .child(seg_pill(ui_svgs::CLOUD_DOWNLOAD, "流媒体为主", false))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "开机自动启动",
                            "在系统启动时自动在后台运行。",
                            BohrSwitch::new(format!("{}-gen-login", self.id), m.launch_at_login)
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
                            "语言",
                            "界面与错误提示使用的语言。",
                            div()
                                .w(px(196.0))
                                .h(px(34.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("简体中文")
                                .child(div().text_color(muted).child("⌄"))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "关闭主窗口时",
                            "选择点击关闭按钮后的应用行为。",
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-gen-close",
                                    self.id
                                ))))
                                .w(px(196.0))
                                .h(px(34.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_tog_tray {
                                        cb("closeToTray", tray_next, w, a);
                                    }
                                })
                                .child(if m.close_to_tray {
                                    "最小化到托盘"
                                } else {
                                    "退出应用"
                                })
                                .child(div().text_color(muted).child("⌄"))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "欢迎向导",
                            "重新走一遍首次使用引导：外观、听歌偏好、曲库与声音设置。",
                            div()
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded_full()
                                .bg(rgba(0xffffff0c))
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(ui_svg_icon(ui_svgs::SPARKLES, px(12.5), ink))
                                .child("重新打开")
                                .into_any_element(),
                            false,
                        )),
                );
            }
            SettingsSectionKey::Appearance => {
                let on_tog_cov = self.actions.on_toggle_bool.clone();
                let on_open_app = self.actions.quick_setup.on_navigate.clone();
                let row_item = |title: &'static str,
                                sub: &'static str,
                                right: AnyElement,
                                has_border: bool| {
                    div()
                        .w_full()
                        .py(px(15.0))
                        .when(has_border, |this| this.border_b_1().border_color(border_c))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(18.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(title),
                                )
                                .child(div().text_size(px(11.5)).text_color(muted).child(sub)),
                        )
                        .child(right)
                };
                let drop_box = |label: &'static str| {
                    div()
                        .w(px(196.0))
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded(px(9.0))
                        .bg(inner_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(label)
                        .child(div().text_color(muted).child("⌄"))
                        .into_any_element()
                };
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
                        .gap(px(8.0))
                        .child(row_item(
                            "自定义主题",
                            "通过 2D/3D 预览调整外观，使用高级工具制作并导出 .TEP 主题插件。",
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-open-theme-studio",
                                    self.id
                                ))))
                                .px(px(16.0))
                                .py(px(8.0))
                                .rounded_full()
                                .bg(rgba(0xffffff0c))
                                .border_1()
                                .border_color(border_c)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_open_app {
                                        cb("appearance", w, a);
                                    }
                                })
                                .child("打开自定义主题")
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .pt(px(6.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("主题与配色"),
                        )
                        .child(row_item(
                            "深浅色",
                            "",
                            div()
                                .p(px(3.0))
                                .rounded(px(10.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(ui_svg_icon(ui_svgs::MONITOR, px(12.0), muted))
                                        .child("系统"),
                                )
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if !dark {
                                            rgba(0x0f172a14)
                                        } else {
                                            rgba(0x00000000)
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(px(11.5))
                                        .text_color(if !dark { ink } else { muted })
                                        .child(ui_svg_icon(
                                            ui_svgs::SUN,
                                            px(12.0),
                                            if !dark { ink } else { muted },
                                        ))
                                        .child("浅色"),
                                )
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if dark {
                                            rgba(0x2563eb22)
                                        } else {
                                            rgba(0x00000000)
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if dark { ink } else { muted })
                                        .child(ui_svg_icon(
                                            ui_svgs::MOON,
                                            px(12.0),
                                            if dark { rgb(0x60a5fa) } else { muted },
                                        ))
                                        .child("深色"),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "完整界面",
                            "暂无可用界面，请在插件管理中安装并启用莱茵生命等完整界面插件。",
                            drop_box("Twilight Echo 默认界面"),
                            true,
                        ))
                        .child(row_item("界面动画", "", drop_box("跟随系统"), false))
                        .child(
                            div()
                                .w_full()
                                .px(px(16.0))
                                .py(px(14.0))
                                .rounded(px(12.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("自定义主题与配色"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child("浅色：蓝 · 深色：蓝"),
                                        ),
                                )
                                .child(div().text_color(muted).child("⌄")),
                        )
                        .child(
                            div()
                                .pt(px(14.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("背景与材质"),
                        )
                        .child(row_item(
                            "背景与界面材质",
                            "在同一处搭配背景、文字和透明材质，预览满意后保存。",
                            div()
                                .w(px(360.0))
                                .px(px(14.0))
                                .py(px(10.0))
                                .rounded(px(12.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .w(px(58.0))
                                                .h(px(36.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff06))
                                                .border_1()
                                                .border_color(border_c)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(ui_svg_icon(
                                                    ui_svgs::SQUARE_OUTLINE,
                                                    px(16.0),
                                                    muted,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(ink)
                                                        .child("纯色背景"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(muted)
                                                        .child("跟随主题"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("编辑  →"),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "封面主题色",
                            "播放页和底栏使用当前专辑封面提取的主题色。",
                            BohrSwitch::new(format!("{}-app-cover", self.id), m.use_cover_theme)
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_cov {
                                        cb("useCoverTheme", v, w, a);
                                    }
                                })
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .w_full()
                                .px(px(16.0))
                                .py(px(14.0))
                                .rounded(px(12.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("系统窗口透明"),
                                        )
                                        .child(div().text_size(px(11.0)).text_color(muted).child(
                                            if m.window_transparency {
                                                "已开启"
                                            } else {
                                                "已关闭"
                                            },
                                        )),
                                )
                                .child(div().text_color(muted).child("⌄")),
                        ),
                );
            }
            SettingsSectionKey::Interface => {
                pane = pane.child(
                    workspace_card(format!("{}-iface-card", self.id), pal).child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(format!(
                                "当前播放栏形态: {} · 标准高度 80px / 悬浮底距 22px · 迷你模式支持全局置顶",
                                m.player_bar_mode
                            )),
                    ),
                );
            }
            SettingsSectionKey::Lyrics => {
                let on_tog_dlyr = self.actions.on_toggle_bool.clone();
                let on_tog_amll = self.actions.on_toggle_bool.clone();
                let dlyr_next = !m.desktop_lyrics_enabled;
                let row_item = |title: &'static str,
                                sub: &'static str,
                                right: AnyElement,
                                has_border: bool| {
                    div()
                        .w_full()
                        .py(px(15.0))
                        .when(has_border, |this| this.border_b_1().border_color(border_c))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(18.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(title),
                                )
                                .when(!sub.is_empty(), |this| {
                                    this.child(
                                        div().text_size(px(11.5)).text_color(muted).child(sub),
                                    )
                                }),
                        )
                        .child(right)
                };
                let checkbox_box = |checked: bool| {
                    div()
                        .size(px(17.0))
                        .rounded(px(4.5))
                        .bg(if checked {
                            rgb(0x2563eb)
                        } else {
                            rgba(0x00000000)
                        })
                        .border_1()
                        .border_color(if checked {
                            rgb(0x3b82f6)
                        } else {
                            rgba(0xffffff38)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xffffff))
                        .when(checked, |this| this.child("✓"))
                };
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
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("歌词来源"),
                        )
                        .child(row_item(
                            "在线歌词回退",
                            "本地歌词不可用时尝试在线搜索，找到后自动显示。默认关闭。",
                            BohrSwitch::new(format!("{}-lyr-online", self.id), false)
                                .size(BohrSwitchSize::Md)
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .pt(px(10.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("播放页歌词"),
                        )
                        .child(row_item(
                            "歌词字体",
                            "主播放页歌词使用的字体，默认跟随界面字体。",
                            div()
                                .w(px(196.0))
                                .h(px(34.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("跟随界面字体")
                                .child(div().text_color(muted).child("⌄"))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "歌词对齐",
                            "歌词整行在播放页中的水平对齐方式。",
                            div()
                                .p(px(3.0))
                                .rounded(px(10.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(rgba(0xffffff16))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("居中对齐"),
                                )
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child("靠左对齐"),
                                )
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child("靠右对齐"),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "歌词字号",
                            "普通行的基准字号，当前行与翻译行按比例跟随。",
                            div()
                                .w(px(240.0))
                                .h(px(34.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(div().text_size(px(11.0)).text_color(muted).child("字号"))
                                .child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .h(px(4.0))
                                        .rounded_full()
                                        .bg(rgb(0xe2e8f0))
                                        .child(
                                            div()
                                                .w(gpui::relative(0.28))
                                                .h_full()
                                                .rounded_full()
                                                .bg(rgb(0x2563eb)),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .left(gpui::relative(0.28))
                                                .top(px(-5.0))
                                                .ml(px(-7.0))
                                                .size(px(14.0))
                                                .rounded_full()
                                                .bg(rgb(0x2563eb)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("18 px"),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "逐字高亮",
                            "按逐字时间戳显示扫光效果。",
                            BohrSwitch::new(format!("{}-lyr-amll", self.id), m.amll_spring_enabled)
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_amll {
                                        cb("amllSpring", v, w, a);
                                    }
                                })
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .w_full()
                                .px(px(16.0))
                                .py(px(14.0))
                                .rounded(px(12.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("更多歌词样式"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child("跟随主题配色"),
                                        ),
                                )
                                .child(div().text_color(muted).child("⌄")),
                        )
                        .child(
                            div()
                                .pt(px(14.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("桌面与任务栏歌词"),
                        )
                        .child(row_item(
                            "启用桌面歌词",
                            "",
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-lyr-chk-desk",
                                    self.id
                                ))))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_tog_dlyr {
                                        cb("desktopLyrics", dlyr_next, w, a);
                                    }
                                })
                                .child(checkbox_box(m.desktop_lyrics_enabled))
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "启用歌词总在最前",
                            "",
                            checkbox_box(true).into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "外文歌词显示翻译",
                            "",
                            checkbox_box(false).into_any_element(),
                            false,
                        )),
                );
            }
            SettingsSectionKey::Playback => {
                let row_item = |title: &'static str,
                                sub: &'static str,
                                right: AnyElement,
                                has_border: bool| {
                    div()
                        .w_full()
                        .py(px(15.0))
                        .when(has_border, |this| this.border_b_1().border_color(border_c))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(18.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(title),
                                )
                                .child(div().text_size(px(11.5)).text_color(muted).child(sub)),
                        )
                        .child(right)
                };
                let drop_box = |label: &'static str, width: f32| {
                    div()
                        .w(px(width))
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded(px(9.0))
                        .bg(inner_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(label)
                        .child(div().text_color(muted).child("⌄"))
                        .into_any_element()
                };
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
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("日常播放"),
                        )
                        .child(row_item(
                            "启动时恢复播放",
                            "默认关闭。开启后下次启动会恢复队列与曲目（可选进度）；不会自动开始播放，需手动点播放。",
                            drop_box("关闭", 196.0),
                            true,
                        ))
                        .child(row_item(
                            "上一首按钮行为",
                            "播放超过 3 秒时点击\"上一首\"，是回到当前歌曲开头，还是直接切到上一首曲目；不超过 3 秒时总是切歌。",
                            drop_box("重播当前歌曲", 196.0),
                            true,
                        ))
                        .child(row_item(
                            "睡眠定时器",
                            "播放器可按默认时长停止，或等待当前曲目、队列结束。",
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child("默认分钟")
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded(px(8.0))
                                        .bg(inner_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .flex()
                                        .items_center()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("30"),
                                )
                                .child("淡出秒数")
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded(px(8.0))
                                        .bg(inner_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .flex()
                                        .items_center()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("10"),
                                )
                                .into_any_element(),
                            true,
                        ))
                        .child(row_item(
                            "网易云播放音质",
                            "自动按 Hi-Res、无损、极高和标准依次回退；也可固定为其中一档。",
                            drop_box("自动（最高可用）", 196.0),
                            false,
                        ))
                        .child(
                            div()
                                .pt(px(14.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("声音输出"),
                        )
                        .child(row_item(
                            "输出设备",
                            "通常保持跟随系统即可；连接耳机、音箱或解码器后，可以在这里切换。",
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(drop_box("跟随系统默认设备", 162.0))
                                .child(div().text_size(px(14.0)).text_color(ink).child("↻"))
                                .into_any_element(),
                            false,
                        ))
                        .child(
                            div()
                                .w_full()
                                .px(px(16.0))
                                .py(px(14.0))
                                .rounded(px(12.0))
                                .bg(inner_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("进阶输出"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child("系统音频输出 · 共享输出"),
                                        ),
                                )
                                .child(div().text_color(muted).child("⌄")),
                        )
                        .child(
                            div()
                                .pt(px(14.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("音频故障排除"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child("没声音、播放卡住或设备异常时，先检查系统音量和输出设备，再尝试下面的恢复操作。"),
                                ),
                        )
                        .child(row_item(
                            "先重启应用内音频引擎",
                            "仅中断 Twilight Echo 播放；保留队列、进度和声音设置，完成后手动继续播放。",
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0x60a5fa))
                                .child("↻  重启音频引擎")
                                .into_any_element(),
                            false,
                        )),
                );
            }
            SettingsSectionKey::Library => {
                pane = pane.child(
                    workspace_card(format!("{}-lib-card", self.id), pal).child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(format!(
                                "已配置 {} 个本地扫描目录 · 实时文件变更监听已就绪",
                                m.quick_setup.folder_count
                            )),
                    ),
                );
            }
            SettingsSectionKey::Storage => {
                let on_lim = self.actions.on_set_number.clone();
                pane = pane.child(workspace_card(format!("{}-st-card", self.id), pal).child(
                    labeled_slider_row(
                        format!("{}-cache-lim", self.id),
                        "离线与流媒体音频缓存上限",
                        "MB",
                        m.cache_limit_mb,
                        256.0,
                        32_768.0,
                        256.0,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_lim {
                                cb("cacheLimitMb", v, w, a);
                            }
                        },
                        pal,
                    ),
                ));
            }
            SettingsSectionKey::Connections => {
                pane = pane
                    .child(workspace_card(format!("{}-conn-card", self.id), pal).child(
                        self.bool_toggle(
                            pal,
                            "smtcEnabled",
                            "Windows SMTC 系统媒体控制集成",
                            "在系统锁屏与音量浮窗显示封面、标题及快捷播放控件",
                            m.smtc_enabled,
                        ),
                    ))
                    .child(
                        BridgeOutputPanel::new(
                            format!("{}-conn-bridge", self.id),
                            m.bridge.clone(),
                        )
                        .actions(self.actions.bridge.clone()),
                    );
            }
            SettingsSectionKey::Hotkeys => {
                pane = pane.child(workspace_card(format!("{}-hk-card", self.id), pal).child(
                    div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                        "支持应用内快捷键与全局媒体键绑定 (Space 播放/暂停 · Ctrl+Left/Right 切歌)",
                    ),
                ));
            }
            SettingsSectionKey::System => {
                pane = pane.child(workspace_card(format!("{}-sys-card", self.id), pal).child(
                    self.bool_toggle(
                        pal,
                        "hardwareAcceleration",
                        "GPU 硬件加速 (Direct3D 11 + GPUI 着色器)",
                        "关闭时退回低功耗合成（可能降低流光背景与玻璃刷新率）",
                        m.hardware_acceleration,
                    ),
                ));
                for form in &m.plugin_forms {
                    pane = pane.child(
                        PluginSettingsFormView::new(
                            format!("{}-pform-{}", self.id, form.panel_id),
                            form.clone(),
                        )
                        .actions(self.actions.plugin_forms.clone()),
                    );
                }
            }
            SettingsSectionKey::Updates => {
                pane = pane.child(
                    workspace_card(format!("{}-upd-card", self.id), pal).child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(pal.fg)
                                    .child(format!("Twilight Echo GPUI · 版本 {}", m.app_version)),
                            )
                            .child(badge_pill(
                                "原生 Rust + GPUI + TAE",
                                pal.primary,
                                pal.primary_soft,
                            )),
                    ),
                );
            }
        }
        pane
    }
}

impl Styled for SettingsPageView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingsPageView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let dark = pal.is_dark;
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let on_search = self.actions.on_search_change.clone();

        let mut sidebar = div()
            .w(px(210.0))
            .flex_shrink_0()
            .pt(px(28.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div().mb(px(14.0)).w_full().child(
                    SearchField::new(
                        format!("{}-search", self.id),
                        self.model.search_query.clone(),
                    )
                    .placeholder("搜索设置")
                    .on_change(move |q, w, a| {
                        if let Some(cb) = &on_search {
                            cb(q, w, a);
                        }
                    }),
                ),
            );

        for sec in ALL_SETTINGS_SECTIONS {
            let active =
                self.model.active_section == sec.key && self.model.search_query.trim().is_empty();
            let key = sec.key;
            let on_sel = self.actions.on_select_section.clone();
            sidebar = sidebar.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-nav-{}",
                        self.id, sec.id_str
                    ))))
                    .w_full()
                    .h(px(38.0))
                    .px(px(12.0))
                    .rounded(px(11.0))
                    .bg(if active {
                        rgba(0x2563eb16)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if active {
                        rgba(0x3b82f638)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(|s| if active { s } else { s.bg(rgba(0xffffff08)) })
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(key, None, w, a);
                        }
                    })
                    .when(active, |this| {
                        this.child(
                            div()
                                .w(px(3.0))
                                .h(px(16.0))
                                .rounded_full()
                                .bg(rgb(0x3b82f6)),
                        )
                    })
                    .child(settings_section_icon(
                        sec.key,
                        px(14.5),
                        if active {
                            rgb(0x60a5fa).into()
                        } else {
                            muted.into()
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(if active {
                                FontWeight::BOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { ink } else { muted })
                            .child(sec.label),
                    ),
            );
        }

        let active_pane = self.render_active_section(&pal);
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(360.0))
            .child(active_pane);

        let container = div()
            .w_full()
            .max_w(px(1160.0))
            .mx_auto()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(56.0))
            .pb(px(48.0))
            .child(sidebar)
            .child(content);

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .px(px(36.0))
            .pt(px(20.0))
            .size_full()
            .overflow_y_scroll()
            .bg(if dark {
                hsla_from_rgb_u8(16, 18, 22, 1.0)
            } else {
                pal.bg
            });
        *root.style() = self.style;
        root.child(container)
    }
}

fn settings_section_icon(key: SettingsSectionKey, size: Pixels, color: Hsla) -> AnyElement {
    match key {
        SettingsSectionKey::Overview => ui_svg_icon(ui_svgs::GRID_FOUR, size, color),
        SettingsSectionKey::General => ui_svg_icon(ui_svgs::SLIDERS_HORIZONTAL, size, color),
        SettingsSectionKey::Appearance => ui_svg_icon(ui_svgs::PALETTE, size, color),
        SettingsSectionKey::Interface => ui_svg_icon(ui_svgs::WINDOW_LAYOUT, size, color),
        SettingsSectionKey::Lyrics => ui_svg_icon(ui_svgs::LYRICS_LINES, size, color),
        SettingsSectionKey::Playback => ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
            .size(size)
            .color(color)
            .into_any_element(),
        SettingsSectionKey::Library => ThemeIcon::new(ThemeIconSlot::LibraryFolder)
            .size(size)
            .color(color)
            .into_any_element(),
        SettingsSectionKey::Storage => ui_svg_icon(ui_svgs::DOWNLOAD_TRAY, size, color),
        SettingsSectionKey::Connections => ui_svg_icon(ui_svgs::LINK_CHAIN, size, color),
        SettingsSectionKey::Hotkeys => ui_svg_icon(ui_svgs::BOLT, size, color),
        SettingsSectionKey::System => ThemeIcon::new(ThemeIconSlot::NavigationSettings)
            .size(size)
            .color(color)
            .into_any_element(),
        SettingsSectionKey::Updates => ui_svg_icon(ui_svgs::INFO_CIRCLE, size, color),
    }
}
