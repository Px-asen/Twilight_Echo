use crate::workspaces::settings_workspace::{
    BridgeOutputActions, BridgeOutputModel, PluginSettingsFormActions, PluginSettingsFormModel,
    SettingsQuickSetupActions, SettingsQuickSetupModel,
};
use gpui::{App, Window};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    Sound,
    Interface,
    Library,
    System,
}

impl SettingsSectionGroup {
    pub fn localized_label(self, locale: crate::locale::UiLocale) -> &'static str {
        use crate::locale::l;
        match self {
            Self::Start => l(locale, "日常操作", "Everyday Controls"),
            Self::Sound => l(locale, "播放体验", "Listening"),
            Self::Interface => l(locale, "界面定制", "Personalization"),
            Self::Library => l(locale, "音乐管理", "Music Management"),
            Self::System => l(locale, "系统与服务", "System & Services"),
        }
    }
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

/// Navigation order for the rail, compact menu, keyboard and overview directory.
/// Keep each group contiguous; section IDs are independent of their position.
pub const ALL_SETTINGS_SECTIONS: &[SettingsSectionInfo] = &[
    SettingsSectionInfo {
        key: SettingsSectionKey::Overview,
        id_str: "overview",
        label: "概览",
        description: "当前状态、常用控制与全部设置。",
        group: SettingsSectionGroup::Start,
        keywords: "overview summary quick setup home",
        icon: ThemeIconSlot::NavigationHome,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::General,
        id_str: "general",
        label: "通用",
        description: "界面语言、首页内容、列表操作与窗口行为。",
        group: SettingsSectionGroup::Start,
        keywords: "general language home launch login tray 启动",
        icon: ThemeIconSlot::NavigationSettings,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Hotkeys,
        id_str: "hotkeys",
        label: "快捷键",
        description: "应用内快捷键、全局组合键与系统媒体键。",
        group: SettingsSectionGroup::Start,
        keywords: "hotkeys shortcut keybind global media keys",
        icon: ThemeIconSlot::NavigationFavorite,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Playback,
        id_str: "playback",
        label: "播放与音效",
        description: "播放习惯、输出设备、曲目衔接与 DSP 音效。",
        group: SettingsSectionGroup::Sound,
        keywords: "playback dsp audio engine device wasapi crossfeed eq 音频引擎",
        icon: ThemeIconSlot::PlaybackVolume,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Lyrics,
        id_str: "lyrics",
        label: "歌词",
        description: "歌词来源、播放页歌词与桌面歌词。",
        group: SettingsSectionGroup::Sound,
        keywords: "lyrics amll translation desktop lyrics ttml",
        icon: ThemeIconSlot::PlaybackQueue,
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
        description: "播放条、播放页、按钮布局与迷你播放器。",
        group: SettingsSectionGroup::Interface,
        keywords: "interface player bar mini player layout",
        icon: ThemeIconSlot::NavigationLayers,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Library,
        id_str: "library",
        label: "媒体库",
        description: "文件夹扫描、实时监控与歌曲资料补全。",
        group: SettingsSectionGroup::Library,
        keywords: "library folders scan watch metadata musicbrainz 媒体库维护",
        icon: ThemeIconSlot::LibraryFolder,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Storage,
        id_str: "storage",
        label: "下载与缓存",
        description: "下载位置、文件命名、缓存管理与清理。",
        group: SettingsSectionGroup::Library,
        keywords: "storage cache download naming cleanup 缓存目录 缓存类型 空间清理",
        icon: ThemeIconSlot::NavigationCloud,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::Connections,
        id_str: "connections",
        label: "连接与集成",
        description: "系统媒体控制、网易云账号、远程控制与网络代理。",
        group: SettingsSectionGroup::System,
        keywords: "connections smtc bridge proxy netease remote",
        icon: ThemeIconSlot::NavigationNetwork,
    },
    SettingsSectionInfo {
        key: SettingsSectionKey::System,
        id_str: "system",
        label: "系统与维护",
        description: "运行性能、备份恢复、插件与日志诊断。",
        group: SettingsSectionGroup::System,
        keywords: "system performance hardware acceleration backup diagnostics plugins 开发者选项",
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

impl SettingsSectionInfo {
    pub const fn localized_label(self, locale: crate::locale::UiLocale) -> &'static str {
        if !locale.is_en() {
            return self.label;
        }
        match self.key {
            SettingsSectionKey::Overview => "Overview",
            SettingsSectionKey::General => "General",
            SettingsSectionKey::Appearance => "Appearance",
            SettingsSectionKey::Interface => "Player Interface",
            SettingsSectionKey::Lyrics => "Lyrics",
            SettingsSectionKey::Playback => "Playback & Audio",
            SettingsSectionKey::Library => "Music Library",
            SettingsSectionKey::Storage => "Downloads & Cache",
            SettingsSectionKey::Connections => "Connections",
            SettingsSectionKey::Hotkeys => "Shortcuts",
            SettingsSectionKey::System => "Maintenance",
            SettingsSectionKey::Updates => "About",
        }
    }

    pub const fn localized_description(self, locale: crate::locale::UiLocale) -> &'static str {
        if !locale.is_en() {
            return self.description;
        }
        match self.key {
            SettingsSectionKey::Overview => {
                "Current status, quick controls and all settings."
            }
            SettingsSectionKey::General => {
                "Language, Home, list actions and window behavior."
            }
            SettingsSectionKey::Appearance => {
                "Themes and colors, background materials, typography, and UI density."
            }
            SettingsSectionKey::Interface => {
                "Player bar, Now Playing, button layout and mini player."
            }
            SettingsSectionKey::Lyrics => {
                "Lyrics sources, Now Playing lyrics styling, and desktop lyrics."
            }
            SettingsSectionKey::Playback => {
                "Playback, output devices, transitions and DSP."
            }
            SettingsSectionKey::Library => {
                "Music folders, file watching, metadata enrichment, and maintenance."
            }
            SettingsSectionKey::Storage => {
                "Download folder and naming, cache location, types, and cleanup."
            }
            SettingsSectionKey::Connections => {
                "System media controls, NetEase account, remote control, and proxy."
            }
            SettingsSectionKey::Hotkeys => {
                "In-app shortcuts, global hotkeys, and system media keys."
            }
            SettingsSectionKey::System => {
                "Performance, backups, plugins and diagnostics."
            }
            SettingsSectionKey::Updates => "Version info, software updates, and project support.",
        }
    }
}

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
    pub disclosure_ids: &'static [&'static str],
    pub fallback_id: Option<&'static str>,
    pub fallback_reason: Option<&'static str>,
}

pub const DEFAULT_SETTINGS_SEARCH_ITEMS: &[SettingsSearchItem] =
    include!("../settings_search_data.rs");

/// Exact section names open that page; a group name lists its pages in navigation order.
pub fn search_settings_items(query: &str) -> Vec<SettingsSearchItem> {
    use crate::locale::UiLocale::{EnUs, ZhCn};
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<(f32, SettingsSearchItem)> = DEFAULT_SETTINGS_SEARCH_ITEMS
        .iter()
        .filter_map(|item| {
            let title = item.title.to_lowercase();
            let english = super::navigation::localized_search_title(item, EnUs).to_lowercase();
            let score = if title == query || english == query {
                4.
            } else if title.starts_with(&query) || english.starts_with(&query) {
                3.
            } else if title.contains(&query) || english.contains(&query) {
                2.
            } else if item.keywords.to_lowercase().contains(&query) {
                1.
            } else {
                0.
            };
            (score > 0.).then_some((score, *item))
        })
        .collect();
    for section in ALL_SETTINGS_SECTIONS {
        if matches
            .iter()
            .any(|(_, item)| item.section == section.key && item.title == section.label)
        {
            continue;
        }
        let title = section.label.to_lowercase();
        let english = section.localized_label(EnUs).to_lowercase();
        let score = if title == query || english == query {
            5.
        } else if section.key != SettingsSectionKey::Overview
            && [ZhCn, EnUs].iter().any(|&locale| section.group.localized_label(locale).to_lowercase() == query)
        {
            3.5
        } else if title.contains(&query) || english.contains(&query) {
            1.5
        } else if format!("{} {}", section.description, section.keywords)
            .to_lowercase()
            .contains(&query)
        {
            0.5
        } else {
            0.
        };
        if score > 0. {
            matches.push((
                score,
                SettingsSearchItem {
                    id: "",
                    section: section.key,
                    title: section.label,
                    description: section.description,
                    keywords: section.keywords,
                    disclosure_ids: &[],
                    fallback_id: None,
                    fallback_reason: None,
                },
            ));
        }
    }
    matches.sort_by(|a, b| b.0.total_cmp(&a.0));
    matches.into_iter().map(|(_, item)| item).collect()
}

/// Unified view-model driving [`SettingsPageView`].
#[derive(Debug, Clone, Copy)]
pub enum LibraryScanCommand {
    Pause(u64),
    Resume(u64),
    Cancel(u64),
}

#[derive(Debug, Clone)]
pub enum MusicMetadataCommand {
    ToggleOpen,
    LanguageMenu(bool),
    EnableAll,
    Language(String),
    RemoveSource(String),
    AddSource(String),
    Availability,
    ReconcileLegacy,
    CompleteLegacyOffline,
    ConfirmLegacyOffline,
    CancelLegacyOffline,
    Configuration,
    /// Starts linking the user's AcoustID account and opens the approval page.
    AcoustidLink,
    /// Opens the approval page of a pending link again.
    AcoustidOpen,
    AcoustidUnlink,
    /// The link changed in the background; read it again.
    AcoustidRefresh,
    /// Opens fanart.tv, where the artist pictures come from and new ones can be added.
    FanartOpen,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicMetadataViewModel {
    pub policy_read: u64,
    pub policy_loading: bool,
    pub policy_message: String,
    pub policy_error: String,
    #[serde(default)]
    pub source_blocker: String,
    #[serde(default)]
    pub can_reread_legacy: bool,
    #[serde(default)]
    pub rereading_legacy: bool,
    #[serde(default)]
    pub can_complete_legacy: bool,
    #[serde(default)]
    pub offline_message: String,
    #[serde(default)]
    pub offline_confirmation: bool,

    pub configuration_open: bool,
    pub source_options: Vec<MetadataSourceOption>,
    pub open: bool,
    pub language_menu_open: bool,
    pub new_imports: bool,
    pub history: bool,
    pub ncm_fallback: bool,
    #[serde(default)]
    pub acoustid: bool,
    /// The AcoustID account link: empty, `pending`, `approved`, `declined`, `expired`,
    /// `revoked` or `unknown`.
    #[serde(default)]
    pub acoustid_state: String,
    #[serde(default)]
    pub acoustid_code: String,
    #[serde(default)]
    pub acoustid_url: String,
    #[serde(default)]
    pub acoustid_busy: bool,
    #[serde(default)]
    pub acoustid_error: String,
    #[serde(default)]
    pub fanart: bool,
    pub language: String,
    pub sources: Vec<String>,
    pub pending_setup: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataSourceOption {
    pub provider: String,
    pub label: String,
    pub available: bool,
    pub descriptions: Vec<String>,
}
impl Default for MusicMetadataViewModel {
    fn default() -> Self {
        Self {
            open: false,
            policy_read: 0,
            policy_loading: false,
            policy_message: String::new(),
            policy_error: String::new(),
            source_blocker: String::new(),
            can_reread_legacy: false,
            rereading_legacy: false,
            can_complete_legacy: false,
            offline_message: String::new(),
            offline_confirmation: false,
            configuration_open: false,
            source_options: Vec::new(),
            language_menu_open: false,
            new_imports: false,
            history: false,
            ncm_fallback: true,
            acoustid: true,
            acoustid_state: String::new(),
            acoustid_code: String::new(),
            acoustid_url: String::new(),
            acoustid_busy: false,
            acoustid_error: String::new(),
            fanart: true,
            language: String::new(),
            pending_setup: true,
            sources: [
                "musicbrainz",
                "vocadb",
                "theaudiodb",
                "discogs",
                "platform.ncm",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScanViewModel {
    pub job_id: u64,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_cancel: bool,
    pub checked_files: usize,
    pub parsed_files: usize,
    pub persisted_tracks: usize,
    pub failed_files: usize,
    pub current_path: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWatchViewModel {
    pub path: String,
    pub status: String,
    pub times: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageSettingsModel {
    pub open: bool,
    pub locale: String,
    pub title: String,
    pub description: String,
    pub system_label: String,
    pub chinese_label: String,
    pub english_label: String,
}

impl Default for LanguageSettingsModel {
    fn default() -> Self {
        Self {
            open: false,
            locale: "zh-CN".into(),
            title: "语言".into(),
            description: "界面与错误提示使用的语言。".into(),
            system_label: "跟随系统".into(),
            chinese_label: "简体中文".into(),
            english_label: "English".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPageModel {
    #[serde(skip)]
    pub system_reduced_motion: bool,
    #[serde(default)]
    pub dsp_enabled: bool,
    #[serde(default)]
    pub library_folders: Vec<String>,
    #[serde(default)]
    pub watch_library: bool,
    #[serde(default)]
    pub library_scan_busy: bool,
    #[serde(default)]
    pub library_scan_status: String,
    #[serde(default)]
    pub library_scan: LibraryScanViewModel,
    #[serde(default)]
    pub library_watchers: Vec<LibraryWatchViewModel>,
    #[serde(default)]
    pub music_metadata: MusicMetadataViewModel,
    #[serde(default)]
    pub library_diagnostics_open: bool,
    #[serde(default)]
    pub genre_separators: String,
    #[serde(default)]
    pub genre_input_revision: u64,
    #[serde(default = "sleep_defaults")]
    pub sleep_values: [u32; 2],
    #[serde(default)]
    pub sleep_input_revisions: [u64; 2],
    #[serde(default)]
    pub library_revision: i64,
    #[serde(default)]
    pub library_reset_pending: bool,
    #[serde(default)]
    pub library_reset_message: String,
    pub active_section: SettingsSectionKey,
    pub active_anchor: Option<String>,
    #[serde(default)]
    pub anchor_revision: u64,
    pub search_anchor_revision: Option<u64>,
    pub search_query: String,
    #[serde(default)]
    pub search_selected: usize,
    #[serde(default)]
    pub search_scroll_revision: u64,
    pub quick_setup: SettingsQuickSetupModel,
    pub bridge: BridgeOutputModel,
    pub plugin_forms: Vec<PluginSettingsFormModel>,
    pub language: String,
    #[serde(default)]
    pub language_ui: LanguageSettingsModel,
    pub launch_at_login: bool,
    pub close_to_tray: bool,
    #[serde(default)]
    pub track_activation_mode: String,
    #[serde(default)]
    pub home_page_mode: String,
    /// `nova` or `classic`.
    pub frontend_edition: String,
    #[serde(default)]
    pub window_lifecycle: WindowLifecycleModel,
    #[serde(default)]
    pub appearance: AppearanceSettingsModel,
    pub use_cover_theme: bool,
    pub window_transparency: bool,
    pub compact_density: bool,
    pub player_bar_mode: String,
    pub desktop_lyrics_enabled: bool,
    #[serde(default)] pub playing_lyrics:serde_json::Value,
    #[serde(default)] pub playing_lyrics_menu:bool,
    #[serde(default)] pub playing_lyrics_details:bool,
    #[serde(default)] pub playing_lyrics_pending:bool,
    #[serde(default)] pub playing_lyrics_error:String,
    #[serde(default)] pub online_lyrics_fallback:bool,
    /// The Apple Music style playing page is chosen over the classic one.
    #[serde(default)] pub apple_lyrics_page:bool,
    #[serde(default)]
    pub desktop_lyrics: serde_json::Value,
    #[serde(default)]
    pub desktop_lyrics_menu: Option<String>,
    #[serde(default)]
    pub desktop_lyrics_advanced: bool,
    #[serde(default)]
    pub desktop_lyrics_error: String,
    pub amll_spring_enabled: bool,
    pub audio_device_name: String,
    #[serde(default)] pub playback: PlaybackSettingsModel,
    pub wasapi_exclusive: bool,
    pub replay_gain_mode: String,
    pub crossfade_seconds: f64,
    #[serde(default="bpm_default")]
    pub auto_analyze_bpm:bool,
    #[serde(default)]
    pub bpm_cache_bytes:u64,
    #[serde(default)]
    pub bpm_clear_pending:bool,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub library_scan_progress_text: String,
    #[serde(default)]
    pub cache_bytes: u64,
    #[serde(default = "default_density_label")]
    pub ui_density_label: String,
    #[serde(default)]
    pub restart_reasons: Vec<String>,
    #[serde(default)]
    pub settings_notice: String,
    #[serde(default)]
    pub settings_error: String,
    #[serde(default)]
    pub global_shortcuts: bool,
    #[serde(default)]
    pub shortcut_enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub global_shortcut_bindings: GlobalShortcutBindingsModel,
    #[serde(default)]
    pub shortcut_statuses: Vec<ShortcutStatusViewModel>,
    #[serde(default)]
    pub shortcut_details_open: bool,
    #[serde(default)]
    pub download_folder: String,
    #[serde(default = "default_provider_string")]
    pub download_naming: String,
    #[serde(default)]
    pub download_embed_metadata: bool,
    #[serde(default)]
    pub download_save_lyrics: bool,
    #[serde(default)]
    pub download_naming_menu_open: bool,
    #[serde(default)]
    pub cache_path: String,
    #[serde(default = "bpm_default")]
    pub cache_policy_cover: bool,
    #[serde(default = "bpm_default")]
    pub cache_policy_lyrics: bool,
    #[serde(default = "bpm_default")]
    pub cache_policy_metadata: bool,
    #[serde(default = "default_provider_string")]
    pub cache_policy_streaming_audio: String,
    #[serde(default)]
    pub cache_audio_menu_open: bool,
    #[serde(default)]
    pub cache_clear_pending: bool,
    #[serde(default)]
    pub loudness_cache_bytes: u64,
    #[serde(default)]
    pub loudness_clear_pending: bool,
    #[serde(default)]
    pub storage_error: String,
    #[serde(default)]
    pub cache_details_open: bool,
    pub smtc_enabled: bool,
    pub hardware_acceleration: bool,
    pub app_version: String,
    #[serde(default)]
    pub updates: UpdatesSettingsModel,
    #[serde(default)]
    pub connections: ConnectionsSettingsModel,
    #[serde(default)]
    pub system: SystemSettingsModel,
}

fn bpm_default()->bool{true}
fn default_provider_string() -> String { "provider".into() }
fn default_density_label() -> String { "标准密度".into() }
fn sleep_defaults() -> [u32; 2] {
    [30, 10]
}

impl Default for SettingsPageModel {
    fn default() -> Self {
        Self {
            dsp_enabled: false,
            library_folders: Vec::new(),
            watch_library: true,
            library_scan_busy: false,
            library_scan_status: String::new(),
            library_scan: LibraryScanViewModel::default(),
            library_watchers: Vec::new(),
            music_metadata: MusicMetadataViewModel::default(),
            library_diagnostics_open: false,
            genre_separators: ",，;；、/".into(),
            genre_input_revision: 0,
            sleep_values: sleep_defaults(),
            sleep_input_revisions: [0, 0],
            library_revision: 0,
            library_reset_pending: false,
            library_reset_message: String::new(),
            active_section: SettingsSectionKey::Overview,
            active_anchor: None,
            anchor_revision: 0,
            search_anchor_revision: None,
            search_query: String::new(),
            search_selected: 0,
            search_scroll_revision: 0,
            system_reduced_motion: false,
            quick_setup: SettingsQuickSetupModel::default(),
            bridge: BridgeOutputModel::default(),
            plugin_forms: Vec::new(),
            language: "zh-CN".into(),
            language_ui: LanguageSettingsModel::default(),
            launch_at_login: false,
            close_to_tray: true,
            track_activation_mode: "singleClick".into(),
            home_page_mode: "auto".into(),
            frontend_edition: "nova".into(),
            window_lifecycle: WindowLifecycleModel::default(),
            appearance: AppearanceSettingsModel::default(),
            use_cover_theme: false,
            window_transparency: true,
            compact_density: false,
            player_bar_mode: "floating".into(),
            desktop_lyrics_enabled: false,
            playing_lyrics:serde_json::Value::Null,playing_lyrics_menu:false,playing_lyrics_details:false,
            playing_lyrics_pending:false,playing_lyrics_error:String::new(),online_lyrics_fallback:false,apple_lyrics_page:false,
            desktop_lyrics: serde_json::Value::Null,
            desktop_lyrics_menu: None,
            desktop_lyrics_advanced: false,
            desktop_lyrics_error: String::new(),
            amll_spring_enabled: true,
            audio_device_name: "默认输出设备".into(),
            playback: PlaybackSettingsModel::default(),
            wasapi_exclusive: false,
            replay_gain_mode: "off".into(),
            crossfade_seconds: 0.0,
            auto_analyze_bpm:true,bpm_cache_bytes:0,bpm_clear_pending:false,
            onboarding_completed: false,
            library_scan_progress_text: String::new(),
            cache_bytes: 0,
            ui_density_label: default_density_label(),
            restart_reasons: Vec::new(),
            settings_notice: String::new(),
            settings_error: String::new(),
            global_shortcuts: false,
            shortcut_enabled: BTreeMap::new(),
            global_shortcut_bindings: GlobalShortcutBindingsModel::default(),
            shortcut_statuses: Vec::new(),
            shortcut_details_open: false,
            download_folder: String::new(),
            download_naming: default_provider_string(),
            download_embed_metadata: false,
            download_save_lyrics: false,
            download_naming_menu_open: false,
            cache_path: String::new(),
            cache_policy_cover: true,
            cache_policy_lyrics: true,
            cache_policy_metadata: true,
            cache_policy_streaming_audio: default_provider_string(),
            cache_audio_menu_open: false,
            cache_clear_pending: false,
            loudness_cache_bytes: 0,
            loudness_clear_pending: false,
            storage_error: String::new(),
            cache_details_open: false,
            smtc_enabled: true,
            hardware_acceleration: true,
            app_version: env!("CARGO_PKG_VERSION").into(),
            updates: UpdatesSettingsModel::default(),
            connections: ConnectionsSettingsModel::default(),
            system: SystemSettingsModel::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdatesSettingsModel {
    pub manual_update_instructions: Option<String>,
    pub checking: bool,
    pub checked_at: i64,
    pub has_check: bool,
    pub has_update: bool,
    pub latest_version: String,
    pub release_url: String,
    pub release_notes: String,
    pub published_at: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub has_checksum: bool,
    pub check_error: String,
    pub progress_phase: String,
    pub progress_percent: u8,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub installer_path: String,
    pub bytes_per_second: Option<u64>,
    pub remaining_seconds: Option<u64>,
    pub progress_message: String,
    pub progress_error: String,
    pub auto_check: bool,
    pub channel: String,
    pub check_interval_hours: u32,
    pub skipped_version: String,
    pub remind_after: i64,
    pub ready_version: String,
    pub pending_install_version: String,
    pub completed_version: String,
    pub notes_open: bool,
    pub channel_menu_open: bool,
    pub interval_menu_open: bool,
    pub action_error: String,
    pub action_notice: String,
}

impl Default for UpdatesSettingsModel {
    fn default() -> Self {
        Self {
            manual_update_instructions:None,
            checking: false,
            checked_at: 0,
            has_check: false,
            has_update: false,
            latest_version: String::new(),
            release_url: String::new(),
            release_notes: String::new(),
            published_at: String::new(),
            asset_name: String::new(),
            asset_size: 0,
            has_checksum: false,
            check_error: String::new(),
            progress_phase: "idle".into(),
            progress_percent: 0,
            received_bytes: 0,
            total_bytes: 0,
            installer_path: String::new(),
            bytes_per_second: None,
            remaining_seconds: None,
            progress_message: String::new(),
            progress_error: String::new(),
            auto_check: true,
            channel: "stable".into(),
            check_interval_hours: 24,
            skipped_version: String::new(),
            remind_after: 0,
            ready_version: String::new(),
            pending_install_version: String::new(),
            completed_version: String::new(),
            notes_open: false,
            channel_menu_open: false,
            interval_menu_open: false,
            action_error: String::new(),
            action_notice: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum UpdatesSettingsCommand {
    Check,
    Download,
    Pause,
    Cancel,
    Install,
    SetAutoCheck(bool),
    ChannelMenu(bool),
    SetChannel(String),
    IntervalMenu(bool),
    SetIntervalHours(u32),
    DismissLater,
    SkipVersion,
    ToggleNotes(bool),
    OpenReleasePage,
    OpenInstallerFolder,
    ExportAudioDiagnostics,
    OpenUrl(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RemotePairingRequestView {
    pub id: String,
    pub device_name: String,
    pub address: String,
    pub verification_code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RemoteTrustedDeviceView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConnectionsSettingsModel {
    pub taskbar_thumbar_buttons_enabled: bool,
    pub auto_check_login: bool,
    pub ncm_sync_enabled: bool,
    pub ncm_sync_available: bool,
    pub ncm_sync_loaded: bool,
    pub ncm_sync_pending: usize,
    pub ncm_sync_last_title: String,
    pub ncm_sync_last_seconds: u64,
    pub ncm_sync_error: String,
    pub external_connections_open: bool,
    pub discord_rpc_enabled: bool,
    pub discord_connected: bool,
    pub discord_error: String,
    pub remote_control_enabled: bool,
    pub remote_plugin_management: bool,
    pub remote_server_name: String,
    pub remote_running: bool,
    pub remote_port: Option<u16>,
    pub remote_client_count: usize,
    pub remote_paired: bool,
    pub remote_discovery_status: String,
    pub remote_discovery_error: String,
    pub remote_pin: String,
    pub remote_urls: Vec<String>,
    pub remote_qr_data_uri: String,
    pub remote_pairing_requests: Vec<RemotePairingRequestView>,
    pub remote_trusted_devices: Vec<RemoteTrustedDeviceView>,
    pub remote_manual_open: bool,
    pub remote_busy: bool,
    pub remote_error: String,
    pub remote_notice: String,
    pub network_proxy_open: bool,
    pub proxy_mode: String,
    pub proxy_mode_menu_open: bool,
    pub proxy_host: String,
    pub proxy_port: u16,
    pub proxy_input_revision: u64,
    pub proxy_allow_direct_fallback: bool,
}

impl Default for ConnectionsSettingsModel {
    fn default() -> Self {
        Self {
            taskbar_thumbar_buttons_enabled: true,
            auto_check_login: true,
            ncm_sync_enabled: true,
            ncm_sync_available: false,
            ncm_sync_loaded: false,
            ncm_sync_pending: 0,
            ncm_sync_last_title: String::new(),
            ncm_sync_last_seconds: 0,
            ncm_sync_error: String::new(),
            external_connections_open: false,
            discord_rpc_enabled: false,
            discord_connected: false,
            discord_error: String::new(),
            remote_control_enabled: false,
            remote_plugin_management: false,
            remote_server_name: "这台电脑".into(),
            remote_running: false,
            remote_port: None,
            remote_client_count: 0,
            remote_paired: false,
            remote_discovery_status: String::new(),
            remote_discovery_error: String::new(),
            remote_pin: String::new(),
            remote_urls: Vec::new(),
            remote_qr_data_uri: String::new(),
            remote_pairing_requests: Vec::new(),
            remote_trusted_devices: Vec::new(),
            remote_manual_open: false,
            remote_busy: false,
            remote_error: String::new(),
            remote_notice: String::new(),
            network_proxy_open: false,
            proxy_mode: "auto".into(),
            proxy_mode_menu_open: false,
            proxy_host: String::new(),
            proxy_port: 0,
            proxy_input_revision: 0,
            proxy_allow_direct_fallback: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ConnectionsSettingsCommand {
    ToggleExternalConnections(bool),
    ToggleRemoteControl(bool),
    RefreshRemoteStatus,
    ToggleRemoteManual(bool),
    RotateRemotePin,
    DecideRemotePairing { request_id: String, allow: bool },
    RevokeRemoteDevice(String),
    CopyRemoteUrl(String),
    ToggleNetworkProxy(bool),
    ProxyModeMenu(bool),
    SetProxyMode(String),
    SetProxyHost(String),
    SetProxyPort(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemSettingsModel {
    pub personal:super::personal_backup_view::Model,
    pub logs_dir: String,
    pub data_dir: String,
    pub plugins_dir: String,
    pub log_bytes: u64,
    pub problem_note: String,
    pub problem_note_revision: u64,
    pub diagnostics_busy: bool,
    pub diagnostics_notice: String,
    pub diagnostics_error: String,
    pub backup_busy: bool,
    pub backup_notice: String,
    pub backup_error: String,
    pub personal_backup_preview_summary: String,
    pub personal_backup_preview_rows: Vec<(String, usize)>,
    pub personal_backup_notice: String,
    pub plugin_settings_open: bool,
    pub developer_options_open: bool,
    pub developer_mode: bool,
}

#[derive(Debug, Clone)]
pub enum SystemSettingsCommand {
    OpenLogsDir,
    SetProblemNote(String),
    MarkProblem,
    ExportDiagnostics,
    ClearHistoryLogs,
    ExportSettingsBackup,
    ImportSettingsBackup,
    PreviewPersonalBackup,
    PersonalBackup(super::personal_backup_view::Command),
    TogglePluginSettings(bool),
    ToggleDeveloperOptions(bool),
    OpenPluginsDir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GlobalShortcutBindingsModel {
    pub volume_up: String,
    pub volume_down: String,
    pub previous: String,
    pub next: String,
    pub play_pause: String,
    pub toggle_desktop_lyrics: String,
    pub toggle_desktop_lyrics_lock: String,
}

impl Default for GlobalShortcutBindingsModel {
    fn default() -> Self {
        Self {
            volume_up: "CommandOrControl+Alt+Up".into(),
            volume_down: "CommandOrControl+Alt+Down".into(),
            previous: "CommandOrControl+Alt+Left".into(),
            next: "CommandOrControl+Alt+Right".into(),
            play_pause: "CommandOrControl+Alt+Space".into(),
            toggle_desktop_lyrics: "CommandOrControl+Alt+D".into(),
            toggle_desktop_lyrics_lock: "CommandOrControl+Alt+L".into(),
        }
    }
}

impl GlobalShortcutBindingsModel {
    pub fn get(&self, key: &str) -> Option<&str> {
        match key {
            "volumeUp" => Some(&self.volume_up),
            "volumeDown" => Some(&self.volume_down),
            "previous" => Some(&self.previous),
            "next" => Some(&self.next),
            "playPause" => Some(&self.play_pause),
            "toggleDesktopLyrics" => Some(&self.toggle_desktop_lyrics),
            "toggleDesktopLyricsLock" => Some(&self.toggle_desktop_lyrics_lock),
            _ => None,
        }
    }

    pub fn set(&mut self, key: &str, value: String) -> bool {
        match key {
            "volumeUp" => self.volume_up = value,
            "volumeDown" => self.volume_down = value,
            "previous" => self.previous = value,
            "next" => self.next = value,
            "playPause" => self.play_pause = value,
            "toggleDesktopLyrics" => self.toggle_desktop_lyrics = value,
            "toggleDesktopLyricsLock" => self.toggle_desktop_lyrics_lock = value,
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ShortcutStatusViewModel {
    pub id: String,
    pub accelerator: String,
    pub action: String,
    pub label: String,
    pub enabled: bool,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum HotkeysSettingsCommand {
    ToggleGlobal(bool),
    ToggleShortcut(String, bool),
    SetBinding(String, String),
    ResetBinding(String),
    ResetAllBindings,
    ToggleDetails(bool),
}

#[derive(Debug, Clone)]
pub enum StorageSettingsCommand {
    ChooseDownloadFolder,
    ClearDownloadFolder,
    NamingMenu(bool),
    SetDownloadNaming(String),
    ToggleEmbedMetadata(bool),
    ToggleSaveLyrics(bool),
    ChooseCacheFolder,
    ResetCacheFolder,
    ToggleCacheArtifact(&'static str, bool),
    AudioCacheMenu(bool),
    SetStreamingAudioCachePolicy(String),
    RequestClearCache,
    RequestClearLoudnessCache,
    ToggleDetails(bool),
}

#[derive(Debug, Clone)]
pub enum GeneralSettingsCommand {
    LanguageMenu(bool),
    Language(String),
    TrackActivation(String),
    HomeMode(String),
    /// `nova` or `classic`.
    FrontendEdition(String),
    /// Plays the welcome screen again over the app.
    ReplayWelcome,
}

#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct PlaybackSettingsModel {
    pub resume:String,
    pub previous:String,
    pub quality:String,
    pub menu:Option<String>,
    pub advanced:bool,
    pub devices_open:bool,
    pub engine_available:bool,
    pub pending:bool,
    pub loaded:bool,
    pub error:String,
    pub warning:String,
    pub backend:String,
    pub device:String,
    pub devices:Vec<serde_json::Value>,
    pub backends:Vec<(String,String)>,
    pub exclusive:bool,
    pub exclusive_available:bool,
    pub auto_release:bool,
    pub volume:f64,
    pub clip_guard:bool,
    pub output_released:bool,
    #[serde(default)] pub transitions: PlaybackTransitionsModel,
    #[serde(default)] pub dsd: PlaybackDsdModel,
    #[serde(default)] pub engine: PlaybackEngineModel,
    #[serde(default)] pub recovery: PlaybackRecoveryModel,
    #[serde(default)] pub dsp: PlaybackDspSettingsModel,
}
impl Default for PlaybackSettingsModel {
    fn default()->Self {Self {
        resume:"off".into(),previous:"restart".into(),quality:"auto".into(),menu:None,
        advanced:false,devices_open:false,engine_available:false,pending:false,loaded:false,error:String::new(),warning:String::new(),
        backend:"wasapi".into(),device:"auto".into(),devices:Vec::new(),backends:Vec::new(),
        exclusive:false,exclusive_available:false,auto_release:false,volume:0.7,clip_guard:true,output_released:false,
        transitions:PlaybackTransitionsModel::default(),
        dsd:PlaybackDsdModel::default(),
        engine:PlaybackEngineModel::default(),
        recovery:PlaybackRecoveryModel::default(),dsp:Default::default(),
    }}
}
#[derive(Debug,Clone)]
pub enum PlaybackSettingsCommand {
    Menu(String,bool),
    Select(String,String),
    Advanced(bool),
    Devices(bool),
    Refresh,
    Exclusive(bool),
    AutoRelease(bool),
    ClipGuard(bool),
    Volume(f64),
    Gapless(bool),
    CrossfadeSeconds(f64),
    DsdRouteEnabled(bool),
    DsdRouteUpsampling(bool),
    DsdRouteStrict(bool),
    Number(String,f64),
    WasapiPushMode(bool),
    RestartAudio,
    RestartWindowsAudio,
    ConfirmWindowsAudio(bool),
    ExportAudioDiagnostics,
    DismissAudioDiagnostics(u64),
    Dsp(DspSetting),
}

#[derive(Debug,Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct PlaybackRecoveryModel {
    pub phase:String,pub kind:String,pub busy:bool,pub available:bool,pub windows:bool,pub error:String,
    pub copy:std::collections::BTreeMap<String,String>,pub export_path:String,
    #[serde(default)] pub export_error:String,
    #[serde(default)] pub export_revision:u64,
}

#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct PlaybackEngineModel {
    pub buffer_frames:u32,
    pub routing:String,
    /// Display number; storage and the native engine use zero-based channels.
    pub asio_channel_start:u32,
    pub wasapi_push:bool,
    pub center_gain:f64,
    pub lfe_gain:f64,
    pub lfe_lowpass_hz:f64,
    pub surround_gain:f64,
    pub side_gain:f64,
    pub surround_delay_ms:f64,
}
#[allow(clippy::approx_constant)] // Matches Electron `upmixCenterGain` contract default (0.7071).
impl Default for PlaybackEngineModel {
    fn default()->Self {Self {
        buffer_frames:0,routing:"auto".into(),asio_channel_start:1,wasapi_push:false,
        center_gain:0.7071,lfe_gain:0.5,lfe_lowpass_hz:120.,surround_gain:0.5,side_gain:0.3,surround_delay_ms:0.,
    }}
}

#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct PlaybackDsdModel {
    pub mode:String,
    pub enabled:bool,
    pub backend:String,
    pub device:String,
    pub apply_to_pcm_to_dsd:bool,
    pub strict_passthrough:bool,
    pub pcm_to_dsd:String,
    pub runtime_status:String,
    pub runtime_active:bool,
    pub backends:Vec<(String,String)>,
    pub devices:Vec<PlaybackDsdDevice>,
}
impl Default for PlaybackDsdModel {
    fn default()->Self { Self {
        mode:"auto".into(),enabled:false,backend:String::new(),device:String::new(),apply_to_pcm_to_dsd:true,
        strict_passthrough:false,pcm_to_dsd:"off".into(),runtime_status:String::new(),runtime_active:false,
        backends:Vec::new(),devices:Vec::new(),
    }}
}
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct PlaybackDsdDevice {pub id:String,pub label:String,pub backend:String,pub proxy:bool}

#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct PlaybackTransitionsModel {
    pub gapless:bool,
    pub crossfade_seconds:f64,
    pub crossfade_curve:String,
    pub crossfade_content:String,
    pub playback_policy:String,
    pub continuity_sample_rate:u32,
    pub crossfade_status:String,
    pub continuity_status:String,
}
impl Default for PlaybackTransitionsModel {
    fn default()->Self {Self {
        gapless:true,crossfade_seconds:0.,crossfade_curve:"linear".into(),crossfade_content:"conservative".into(),
        playback_policy:"bit-perfect-first".into(),continuity_sample_rate:48000,
        crossfade_status:String::new(),continuity_status:String::new(),
    }}
}

#[derive(Debug, Clone)]
pub enum WindowLifecycleCommand {
    CloseMenu(bool),
    AutoMenu(bool),
    CloseBehavior(String),
    AutoEntry(String),
    EnterAfterglow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowLifecycleModel {
    pub close_behavior: String,
    pub auto_entry: String,
    pub unload_hidden: bool,
    pub ready: bool,
    pub close_menu: bool,
    pub auto_menu: bool,
}
impl Default for WindowLifecycleModel {
    fn default() -> Self {
        Self {
            close_behavior: "quit".into(),
            auto_entry: "off".into(),
            unload_hidden: true,
            ready: false,
            close_menu: false,
            auto_menu: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppearanceSettingsCommand {
    OpenThemeStudio,
    OpenBackgroundCustomizer,
    SetThemeMode(String),
    ToggleExperienceMenu(bool),
    SetStartupExperience(String),
    ToggleMotionMenu(bool),
    SetMotionPreference(String),
    ToggleAccentDisclosure,
    SetLightAccent(String),
    SetDarkAccent(String),
    ToggleTransparencyDisclosure,
    SetWindowSurfaceOpacity(f64),
    SetWindowSurfaceBlur(f64),
    SetWindowCardOpacity(f64),
    SetWindowCardBlur(f64),
    ToggleFontMenu(bool),
    SetFontFamily(String),
    ToggleRenderingMenu(bool),
    SetFontRendering(String),
    ToggleDensityMenu(bool),
    SetUiDensity(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettingsModel {
    pub theme_mode: String,
    pub motion_preference: String,
    pub light_accent_color: String,
    pub dark_accent_color: String,
    pub surface_material: String,
    pub font_family: String,
    pub font_rendering: String,
    pub ui_density: String,
    pub background_summary: String,
    pub background_subtitle: String,
    pub startup_experience_id: String,
    pub startup_experience_label: String,
    pub startup_experiences: Vec<(String, String)>,
    pub installed_fonts: Vec<String>,
    pub window_transparency_supported: bool,
    pub window_surface_opacity: f64,
    pub window_surface_blur: f64,
    pub window_card_opacity: f64,
    pub window_card_blur: f64,
    pub accent_disclosure_open: bool,
    pub transparency_disclosure_open: bool,
    pub experience_menu_open: bool,
    pub motion_menu_open: bool,
    pub font_menu_open: bool,
    pub rendering_menu_open: bool,
    pub density_menu_open: bool,
}

impl Default for AppearanceSettingsModel {
    fn default() -> Self {
        Self {
            theme_mode: "system".into(),
            motion_preference: "system".into(),
            light_accent_color: "#2563eb".into(),
            dark_accent_color: "#3b82f6".into(),
            surface_material: "standard".into(),
            font_family: "system".into(),
            font_rendering: "auto".into(),
            ui_density: "standard".into(),
            background_summary: "纯色背景".into(),
            background_subtitle: "跟随主题".into(),
            startup_experience_id: String::new(),
            startup_experience_label: "Twilight Echo 默认界面".into(),
            startup_experiences: Vec::new(),
            installed_fonts: Vec::new(),
            window_transparency_supported: true,
            window_surface_opacity: 55.0,
            window_surface_blur: 0.0,
            window_card_opacity: 60.0,
            window_card_blur: 24.0,
            accent_disclosure_open: false,
            transparency_disclosure_open: false,
            experience_menu_open: false,
            motion_menu_open: false,
            font_menu_open: false,
            rendering_menu_open: false,
            density_menu_open: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct SettingsPageActions {
    pub on_playing_lyrics: Option<Rc<dyn Fn(PlayingLyricsCommand, &mut Window, &mut App)>>,
    pub on_playback: Option<Rc<dyn Fn(PlaybackSettingsCommand, &mut Window, &mut App)>>,
    pub on_desktop_lyrics: Option<Rc<dyn Fn(DesktopLyricsCommand, &mut Window, &mut App)>>,
    pub on_reopen_onboarding:Option<Rc<dyn Fn(&mut Window,&mut App)>>,
    pub on_appearance: Option<Rc<dyn Fn(AppearanceSettingsCommand, &mut Window, &mut App)>>,
    pub on_open_appearance_part: Option<
        Rc<dyn Fn(crate::workspaces::appearance_workspace::AppearancePartId, &mut Window, &mut App)>,
    >,
    pub on_search_key: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_search_hover: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_general: Option<Rc<dyn Fn(GeneralSettingsCommand, &mut Window, &mut App)>>,
    pub on_window_lifecycle: Option<Rc<dyn Fn(WindowLifecycleCommand, &mut Window, &mut App)>>,
    pub on_sleep_default: Option<Rc<dyn Fn(usize, String, &mut Window, &mut App)>>,
    pub on_genre_separators: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_reset_library: Option<Rc<dyn Fn(i64, &mut Window, &mut App)>>,
    pub on_add_library_folder: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_remove_library_folder: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_scan_library: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_control_library_scan: Option<Rc<dyn Fn(LibraryScanCommand, &mut Window, &mut App)>>,
    pub on_music_metadata: Option<Rc<dyn Fn(MusicMetadataCommand, &mut Window, &mut App)>>,
    pub on_toggle_library_diagnostics: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_select_section:
        Option<Rc<dyn Fn(SettingsSectionKey, Option<String>, &mut Window, &mut App)>>,
    pub on_search_change: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_search_fallback: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_request_bpm_clear:Option<Rc<dyn Fn(&mut Window,&mut App)>>,
    pub on_toggle_bool: Option<Rc<dyn Fn(&'static str, bool, &mut Window, &mut App)>>,
    pub on_set_number: Option<Rc<dyn Fn(&'static str, f64, &mut Window, &mut App)>>,
    pub on_reset_group: Option<Rc<dyn Fn(&'static str, &mut Window, &mut App)>>,
    pub on_open_dsp_rack: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_relaunch: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_hotkeys: Option<Rc<dyn Fn(HotkeysSettingsCommand, &mut Window, &mut App)>>,
    pub on_storage: Option<Rc<dyn Fn(StorageSettingsCommand, &mut Window, &mut App)>>,
    pub on_updates: Option<Rc<dyn Fn(UpdatesSettingsCommand, &mut Window, &mut App)>>,
    pub on_connections: Option<Rc<dyn Fn(ConnectionsSettingsCommand, &mut Window, &mut App)>>,
    pub on_system: Option<Rc<dyn Fn(SystemSettingsCommand, &mut Window, &mut App)>>,
    pub quick_setup: SettingsQuickSetupActions,
    pub bridge: BridgeOutputActions,
    pub plugin_forms: PluginSettingsFormActions,
}

#[derive(Debug, Clone)]
pub enum DesktopLyricsCommand {
    Patch(serde_json::Value),
    Menu(String, bool),
    Advanced(bool),
    Color(String),
}

#[derive(Debug,Clone)]
pub enum PlayingLyricsCommand {
    Set(String,serde_json::Value,bool),
    Menu(bool),
    Details(bool),
    Color(String),
    OpenEditor,
    RetrySave,
    ApplePage(bool),
}

#[derive(Debug,Clone)]
pub enum DspSetting {
    Master(bool),Eq(bool),Crossfeed(bool),Convolver(bool),ReplayClip(bool),Fft(bool),
    HeadphonePreset,DynamicPreset,Bypass,ChooseIr,SetIr(std::path::PathBuf),ResetIr,
    VstEnabled(bool),ChooseVstRoot,AddVstRoot(std::path::PathBuf),RemoveVstRoot(std::path::PathBuf),RescanVst,
}
#[derive(Debug,Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct PlaybackDspSettingsModel {
    pub processing:serde_json::Value,pub input:String,pub processing_active:bool,pub output:String,pub output_format:String,pub loudnorm:String,
    #[serde(default)] pub vst_scanning:bool,
    pub vst_enabled:bool,pub vst_helpers:bool,pub vst_roots:Vec<String>,pub vst_entries:usize,pub vst_quarantined:usize,
}
