//! Application navigation model, 18 canonical page targets, collapsible sidebar layout,
//! LIFO back-handler stack, 80 ms history command dedupe, Settings search index, and
//! Pinyin-aware Command Palette registry.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use twilight_db::pinyin::get_pinyin_initials;
use twilight_db::search::normalize_search_text;

use crate::i18n::{AppLocale, Translator};

#[path = "navigation_catalog.rs"] mod catalog;
pub use catalog::NavigationCatalog;

/// Maximum navigation history depth retained for backward/forward travel.
pub const MAX_NAVIGATION_HISTORY: usize = 50;
/// Deduplication window (ms) suppressing duplicate Windows `WM_APPCOMMAND` + `mouseup` XBUTTON
/// deliveries for one physical button click (`historyNavigation.ts`).
pub const HISTORY_DEDUPE_WINDOW_MS: i64 = 80;

/// Tabs inside the streaming surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamingPageTab {
    #[default]
    Home,
    Discover,
    Library,
    Cloud,
    Search,
}

impl StreamingPageTab {
    /// Canonical string identifier for the streaming tab.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Discover => "discover",
            Self::Library => "library",
            Self::Cloud => "cloud",
            Self::Search => "search",
        }
    }
}

/// Scope selector for the Recent / History page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecentScope {
    #[default]
    Device,
    All,
}

/// Plugin UI contribution descriptor for custom plugin pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPageContribution {
    pub plugin_id: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub unavailable_reason: Option<String>,
}

/// All supported top-level page destinations (16 built-in pages + Zones + dynamic Plugin pages = 18 canonical targets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NavigationPageTarget {
    Local {
        category: String,
        #[serde(default)]
        filter: Option<String>,
    },
    Streaming {
        tab: StreamingPageTab,
    },
    Recent {
        #[serde(default)]
        scope: RecentScope,
    },
    Radio,
    Network,
    Zones,
    Plugin {
        page: PluginPageContribution,
    },
}

impl Default for NavigationPageTarget {
    fn default() -> Self {
        Self::Local {
            category: "dashboard".to_string(),
            filter: None,
        }
    }
}

impl NavigationPageTarget {
    /// Returns the default home page target (`local` -> `"dashboard"`).
    pub fn local_home() -> Self {
        Self::default()
    }

    /// Canonical target identifier matching `navigationTargetId()` in `navigationPages.ts`.
    pub fn target_id(&self) -> String {
        match self {
            Self::Local { category, .. } => match category.as_str() {
                "dashboard" => "local-home".to_string(),
                "aggregate" => "playlists".to_string(),
                other => other.to_string(),
            },
            Self::Streaming { tab } => match tab {
                StreamingPageTab::Home => "streaming-home".to_string(),
                StreamingPageTab::Discover => "discover".to_string(),
                StreamingPageTab::Library => "library".to_string(),
                StreamingPageTab::Cloud => "cloud".to_string(),
                StreamingPageTab::Search => "search".to_string(),
            },
            Self::Recent { .. } => "recent".to_string(),
            Self::Radio => "radio".to_string(),
            Self::Network => "network".to_string(),
            Self::Zones => "zones".to_string(),
            Self::Plugin { page } => format!("plugin:{}:{}", page.plugin_id, page.id),
        }
    }
}

/// Page definition kind (`built-in` or `plugin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NavigationPageKind {
    Builtin,
    Plugin,
}

/// Navigation sidebar entry descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationPageDefinition {
    pub id: String,
    pub kind: NavigationPageKind,
    pub title: String,
    pub description: String,
    pub default_visible: bool,
    pub unavailable_reason: Option<String>,
    pub target: NavigationPageTarget,
}

/// Shared sidebar ordering & hidden-page preferences (`AppSettings.navigation_pages`).
pub use crate::settings::NavigationPagePreferences;

#[inline]
const fn pick_locale(locale: AppLocale, zh: &'static str, en: &'static str) -> &'static str {
    match locale {
        AppLocale::ZhCn => zh,
        AppLocale::EnUs => en,
    }
}

/// Returns the 16 canonical built-in sidebar page definitions localized for `locale`
/// (13 default-visible + 3 optional).
///
/// Alongside [`NavigationPageTarget::Zones`] and [`NavigationPageTarget::Plugin`], this forms
/// the full 18-target application navigation surface.
pub fn builtin_navigation_pages_for(locale: AppLocale) -> Vec<NavigationPageDefinition> {
    vec![
        NavigationPageDefinition {
            id: "local-home".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "主页", "Home").to_string(),
            description: pick_locale(
                locale,
                "继续收听、本地音乐与在线发现",
                "Resume listening, local music, and online discovery",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "dashboard".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "streaming-home".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "推荐主页", "Discover Home").to_string(),
            description: pick_locale(
                locale,
                "各音源推荐与私人 FM",
                "Recommendations across sources and Private FM",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Streaming {
                tab: StreamingPageTab::Home,
            },
        },
        NavigationPageDefinition {
            id: "discover".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "发现歌单", "Discover Playlists").to_string(),
            description: pick_locale(
                locale,
                "按平台浏览在线歌单",
                "Browse online playlists by source",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Streaming {
                tab: StreamingPageTab::Discover,
            },
        },
        NavigationPageDefinition {
            id: "library".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "我的音乐库", "My Music Library").to_string(),
            description: pick_locale(
                locale,
                "平台的我喜欢、歌单、收藏专辑和歌手",
                "Liked songs, playlists, saved albums, and artists",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Streaming {
                tab: StreamingPageTab::Library,
            },
        },
        NavigationPageDefinition {
            id: "cloud".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "音乐云盘", "Cloud Drive").to_string(),
            description: pick_locale(locale, "网易云音乐云盘", "NetEase Cloud Music Drive")
                .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Streaming {
                tab: StreamingPageTab::Cloud,
            },
        },
        NavigationPageDefinition {
            id: "allSongs".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "所有歌曲", "All Songs").to_string(),
            description: pick_locale(locale, "浏览本地曲库", "Browse local music library")
                .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "allSongs".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "albums".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "专辑", "Albums").to_string(),
            description: pick_locale(locale, "本地专辑", "Local albums").to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "albums".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "artists".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "艺术家", "Artists").to_string(),
            description: pick_locale(locale, "本地艺术家", "Local artists").to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "artists".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "playlists".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "歌单", "Playlists").to_string(),
            description: pick_locale(
                locale,
                "应用收藏、应用歌单与聚合歌单",
                "Favorites, local playlists, and aggregate playlists",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "playlists".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "folders".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "文件夹", "Folders").to_string(),
            description: pick_locale(locale, "按目录浏览本地音乐", "Browse local music by directory")
                .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "folders".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "genres".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "流派", "Genres").to_string(),
            description: pick_locale(locale, "按流派浏览本地音乐", "Browse local music by genre")
                .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "genres".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "search".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "搜索", "Search").to_string(),
            description: pick_locale(
                locale,
                "搜索本地与在线歌曲、歌单和歌手",
                "Search local and online tracks, playlists, and artists",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Streaming {
                tab: StreamingPageTab::Search,
            },
        },
        NavigationPageDefinition {
            id: "recent".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "最近播放", "Recently Played").to_string(),
            description: pick_locale(
                locale,
                "分别查看本机记录与平台历史",
                "View local playback history and platform history",
            )
            .to_string(),
            default_visible: true,
            unavailable_reason: None,
            target: NavigationPageTarget::Recent {
                scope: RecentScope::Device,
            },
        },
        NavigationPageDefinition {
            id: "analytics".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "统计仪表盘", "Listening Stats").to_string(),
            description: pick_locale(locale, "聆听统计与排行", "Listening analytics and rankings")
                .to_string(),
            default_visible: false,
            unavailable_reason: None,
            target: NavigationPageTarget::Local {
                category: "analytics".to_string(),
                filter: None,
            },
        },
        NavigationPageDefinition {
            id: "radio".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "电台 / 播客", "Radio / Podcasts").to_string(),
            description: pick_locale(
                locale,
                "电台与播客订阅",
                "Radio stations and podcast subscriptions",
            )
            .to_string(),
            default_visible: false,
            unavailable_reason: None,
            target: NavigationPageTarget::Radio,
        },
        NavigationPageDefinition {
            id: "network".to_string(),
            kind: NavigationPageKind::Builtin,
            title: pick_locale(locale, "网络源", "Network Sources").to_string(),
            description: pick_locale(
                locale,
                "浏览与管理网络音乐源",
                "Browse and manage network music sources",
            )
            .to_string(),
            default_visible: false,
            unavailable_reason: None,
            target: NavigationPageTarget::Network,
        },
    ]
}

/// Returns the 16 canonical built-in sidebar page definitions in the default `zh-CN` locale.
pub fn builtin_navigation_pages() -> Vec<NavigationPageDefinition> {
    builtin_navigation_pages_for(AppLocale::ZhCn)
}

/// Returns all 18 canonical [`NavigationPageTarget`] kinds/variants including [`NavigationPageTarget::Zones`]
/// and an illustrative [`NavigationPageTarget::Plugin`] slot.
pub fn all_canonical_navigation_targets() -> Vec<NavigationPageTarget> {
    let mut out: Vec<NavigationPageTarget> = builtin_navigation_pages()
        .into_iter()
        .map(|p| p.target)
        .collect();
    out.push(NavigationPageTarget::Zones);
    out.push(NavigationPageTarget::Plugin {
        page: PluginPageContribution {
            plugin_id: "builtin".to_string(),
            id: "sample".to_string(),
            title: "扩展页面".to_string(),
            description: String::new(),
            command: "open".to_string(),
            unavailable_reason: None,
        },
    });
    out
}

/// Merges the 16 built-in pages (localized for `locale`) with active sidebar plugin contributions.
pub fn build_navigation_pages_for(
    locale: AppLocale,
    plugins: &[PluginPageContribution],
) -> Vec<NavigationPageDefinition> {
    let mut out = builtin_navigation_pages_for(locale);
    for plugin in plugins {
        out.push(NavigationPageDefinition {
            id: format!("plugin:{}:{}", plugin.plugin_id, plugin.id),
            kind: NavigationPageKind::Plugin,
            title: plugin.title.clone(),
            description: plugin.description.clone(),
            default_visible: true,
            unavailable_reason: plugin.unavailable_reason.clone(),
            target: NavigationPageTarget::Plugin {
                page: plugin.clone(),
            },
        });
    }
    out
}

/// Merges the 16 built-in pages with active sidebar plugin contributions.
pub fn build_navigation_pages(plugins: &[PluginPageContribution]) -> Vec<NavigationPageDefinition> {
    build_navigation_pages_for(AppLocale::ZhCn, plugins)
}

/// Orders `pages` according to `preferences.order`, appending unknown/new pages at the end.
pub fn order_navigation_pages(
    pages: &[NavigationPageDefinition],
    preferences: &NavigationPagePreferences,
) -> Vec<NavigationPageDefinition> {
    let by_id: HashMap<&str, &NavigationPageDefinition> =
        pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut seen = HashSet::new();
    let mut ordered = Vec::with_capacity(pages.len());

    for id in &preferences.order {
        if let Some(page) = by_id.get(id.as_str())
            && seen.insert(page.id.as_str())
        {
            ordered.push((*page).clone());
        }
    }
    for page in pages {
        if seen.insert(page.id.as_str()) {
            ordered.push(page.clone());
        }
    }
    ordered
}

/// Returns `true` when `page` should be shown in the sidebar given `preferences`.
pub fn is_navigation_page_visible(
    page: &NavigationPageDefinition,
    preferences: &NavigationPagePreferences,
) -> bool {
    let is_hidden = preferences.hidden.iter().any(|h| h == &page.id);
    if page.default_visible {
        !is_hidden
    } else {
        preferences.order.iter().any(|id| id == &page.id) && !is_hidden
    }
}

/// Creates an immutable editable preference draft preserving hidden or temporarily unloaded plugin IDs.
pub fn create_navigation_page_draft(
    pages: &[NavigationPageDefinition],
    saved: &NavigationPagePreferences,
) -> NavigationPagePreferences {
    let mut order = saved.order.clone();
    let mut hidden = saved.hidden.clone();
    for page in pages {
        if !order.contains(&page.id) {
            order.push(page.id.clone());
        }
        if !is_navigation_page_visible(page, saved) && !hidden.contains(&page.id) {
            hidden.push(page.id.clone());
        }
    }
    NavigationPagePreferences {
        version: 1,
        order,
        hidden,
    }
}

/// Returns a new [`NavigationPagePreferences`] with `source_id` moved to `target_id`'s index.
pub fn move_navigation_page(
    draft: &NavigationPagePreferences,
    source_id: &str,
    target_id: &str,
) -> NavigationPagePreferences {
    let mut next = draft.clone();
    let Some(from_idx) = next.order.iter().position(|id| id == source_id) else {
        return next;
    };
    let Some(to_idx) = next.order.iter().position(|id| id == target_id) else {
        return next;
    };
    let item = next.order.remove(from_idx);
    next.order.insert(to_idx, item);
    next
}

/// Collapsible sidebar group identifier (`streaming` | `local-library`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarGroupId {
    #[serde(rename = "streaming")]
    Streaming,
    #[serde(rename = "local-library")]
    LocalLibrary,
}

impl SidebarGroupId {
    /// Localized sidebar group heading (`流媒体音乐` / `Streaming`, `音乐库` / `Music Library`).
    pub const fn label(self, locale: AppLocale) -> &'static str {
        match self {
            Self::Streaming => pick_locale(locale, "流媒体音乐", "Streaming"),
            Self::LocalLibrary => pick_locale(locale, "音乐库", "Music Library"),
        }
    }
}

/// Returns the sidebar group owning `page_id`, or `None` for standalone entries (`local-home`, `search`, `recent`, plugin pages).
pub fn sidebar_group_id(page_id: &str) -> Option<SidebarGroupId> {
    match page_id {
        "streaming-home" | "discover" | "library" | "cloud" | "radio" | "network" => {
            Some(SidebarGroupId::Streaming)
        }
        "allSongs" | "albums" | "artists" | "playlists" | "folders" | "genres" | "analytics" => {
            Some(SidebarGroupId::LocalLibrary)
        }
        _ => None,
    }
}

/// Entry rendered in the collapsible left navigation sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarEntry {
    Page(NavigationPageDefinition),
    Group {
        id: SidebarGroupId,
        pages: Vec<NavigationPageDefinition>,
    },
}

impl SidebarEntry {
    /// Entry key matching either `page.id` or `"streaming"` / `"local-library"`.
    pub fn id(&self) -> &str {
        match self {
            Self::Page(page) => &page.id,
            Self::Group { id, .. } => match id {
                SidebarGroupId::Streaming => "streaming",
                SidebarGroupId::LocalLibrary => "local-library",
            },
        }
    }
}

/// Builds the grouped sidebar tree from ordered/visible pages (`sidebarNavigation.ts`).
///
/// Groups (`streaming`, `local-library`) appear at the first member's slot, while `search`
/// immediately follows `local-home` when both are standalone entries.
pub fn build_sidebar_entries(pages: &[NavigationPageDefinition]) -> Vec<SidebarEntry> {
    let mut entries: Vec<SidebarEntry> = Vec::new();
    let mut group_indices: HashMap<SidebarGroupId, usize> = HashMap::new();

    for page in pages {
        if let Some(group_id) = sidebar_group_id(&page.id) {
            if let Some(&idx) = group_indices.get(&group_id) {
                if let SidebarEntry::Group {
                    pages: children, ..
                } = &mut entries[idx]
                {
                    children.push(page.clone());
                }
            } else {
                let idx = entries.len();
                group_indices.insert(group_id, idx);
                entries.push(SidebarEntry::Group {
                    id: group_id,
                    pages: vec![page.clone()],
                });
            }
        } else {
            entries.push(SidebarEntry::Page(page.clone()));
        }
    }

    if let Some(home_pos) = entries
        .iter()
        .position(|e| matches!(e, SidebarEntry::Page(p) if p.id == "local-home"))
        && let Some(search_pos) = entries
            .iter()
            .position(|e| matches!(e, SidebarEntry::Page(p) if p.id == "search"))
        && search_pos != home_pos + 1
    {
        let search_entry = entries.remove(search_pos);
        let new_home_pos = entries
            .iter()
            .position(|e| matches!(e, SidebarEntry::Page(p) if p.id == "local-home"))
            .unwrap_or(0);
        entries.insert(new_home_pos + 1, search_entry);
    }

    entries
}

/// Foreground modal / drawer overlays managed above the active page target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NavigationOverlay {
    Playing,
    Login,
    Settings,
    Appearance,
    /// Legacy alias auto-migrated onto [`Self::Appearance`] (`studio` tab) on restore.
    Theme,
    Plugins,
    Equalizer,
    Dsp,
}

/// Normalized Settings section identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsSection {
    #[default]
    Overview,
    Playback,
    Dsp,
    Library,
    Storage,
    Lyrics,
    Appearance,
    Interface,
    Hotkeys,
    Connections,
    System,
    Updates,
}

/// Maps both current and legacy Settings section names onto canonical [`SettingsSection`] + optional anchor.
pub fn normalize_settings_section(raw: &str) -> (SettingsSection, Option<&'static str>) {
    match raw.trim().to_ascii_lowercase().as_str() {
        "overview" => (SettingsSection::Overview, None),
        "playback" | "audio" | "audio-output" | "automix" => (SettingsSection::Playback, None),
        "dsp" | "eq" | "equalizer" => (SettingsSection::Dsp, None),
        "library" => (SettingsSection::Library, None),
        "storage" | "cache" | "download" | "downloads" => (SettingsSection::Storage, None),
        "lyrics" | "desktop-lyrics" => (SettingsSection::Lyrics, None),
        "appearance" | "theme" => (SettingsSection::Appearance, None),
        "interface" | "mini-player" | "player-bar" => (SettingsSection::Interface, None),
        "hotkeys" | "shortcuts" => (SettingsSection::Hotkeys, None),
        "connections" | "network" | "proxy" | "remote" => (SettingsSection::Connections, None),
        "system" | "general" | "backup" => (SettingsSection::System, None),
        "updates" | "about" | "update" => (SettingsSection::Updates, None),
        _ => (SettingsSection::Overview, None),
    }
}

/// Sub-tab inside the Appearance workspace overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppearanceWorkspaceTab {
    #[default]
    Adjust,
    Studio,
    Workshop,
}

/// Domain category inside Theme Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeStudioDomain {
    #[default]
    Presets,
    Personalization,
    Shell,
    Navigation,
    Library,
    Typography,
    Player,
    Windows,
    Motion,
    Advanced,
}

/// Directional page transition animation name (`motion/policy.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PageMotionDirection {
    #[default]
    PageDown,
    PageUp,
    PageForward,
    PageBack,
}

/// Serializable snapshot of navigation state (`NAVIGATION_SESSION_KEY`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationSessionDocument {
    pub version: u8,
    pub page_target: NavigationPageTarget,
    pub history: Vec<NavigationPageTarget>,
    pub last_local: NavigationPageTarget,
    pub overlay: Option<NavigationOverlay>,
    pub overlay_history: Vec<Option<NavigationOverlay>>,
    pub menu_open: bool,
    pub settings_section: SettingsSection,
    pub theme_studio_domain: ThemeStudioDomain,
    pub appearance_tab: AppearanceWorkspaceTab,
    pub login_profile_mode: bool,
    pub login_provider_id: Option<String>,
}

/// Registered in-page back-button handler entry (LIFO).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackHandlerEntry {
    pub id: u64,
    pub label: Option<String>,
}

/// LIFO back-handler stack paired with [`NavigationController`] for deep sub-views & dismissals.
#[derive(Debug, Default)]
pub struct BackStack {
    next_id: u64,
    entries: Vec<BackHandlerEntry>,
}

impl BackStack {
    /// Pushes a back handler returning its unique token ID.
    pub fn push(&mut self, label: Option<String>) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(BackHandlerEntry { id, label });
        id
    }

    /// Removes a specific handler token ID when its owning surface unmounts.
    pub fn remove(&mut self, id: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    /// Peeks the top-most back handler hint label.
    pub fn top_hint(&self) -> Option<&str> {
        self.entries.last().and_then(|e| e.label.as_deref())
    }

    /// Pops and returns the newest registered handler entry.
    pub fn pop(&mut self) -> Option<BackHandlerEntry> {
        self.entries.pop()
    }

    /// Returns `true` when at least one in-page back handler is registered.
    pub fn can_go_back(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Number of active stacked back handlers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no handlers are stacked.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// History travel direction triggered by keyboard shortcuts or mouse XBUTTONs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryDirection {
    Back,
    Forward,
}

/// Deduplicates simultaneous AppCommand IPC and mouse-up side button presses within [`HISTORY_DEDUPE_WINDOW_MS`].
#[derive(Debug, Default)]
pub struct HistoryCommandRouter {
    last_back_ms: Option<i64>,
    last_forward_ms: Option<i64>,
}

impl HistoryCommandRouter {
    /// Attempts to run `direction` via `handler`, suppressing duplicates within `80ms`
    /// only when the previous execution succeeded.
    pub fn run_with<F>(&mut self, direction: HistoryDirection, now_ms: i64, mut handler: F) -> bool
    where
        F: FnMut(HistoryDirection) -> bool,
    {
        let slot = match direction {
            HistoryDirection::Back => &mut self.last_back_ms,
            HistoryDirection::Forward => &mut self.last_forward_ms,
        };
        if let Some(prev) = *slot
            && (now_ms - prev).abs() < HISTORY_DEDUPE_WINDOW_MS
        {
            return false;
        }
        let handled = handler(direction);
        if handled {
            *slot = Some(now_ms);
        }
        handled
    }

    /// Maps mouse buttons (`3` = Back / XBUTTON1, `4` = Forward / XBUTTON2), returning `true` when handled.
    pub fn handle_mouse_button<F>(&mut self, mouse_button: u16, now_ms: i64, handler: F) -> bool
    where
        F: FnMut(HistoryDirection) -> bool,
    {
        match mouse_button {
            3 => self.run_with(HistoryDirection::Back, now_ms, handler),
            4 => self.run_with(HistoryDirection::Forward, now_ms, handler),
            _ => false,
        }
    }
}

/// Stateful navigation controller owning active page, history stacks, overlays, and Settings anchor state.
#[derive(Debug)]
pub struct NavigationController {
    page_target: NavigationPageTarget,
    history: Vec<NavigationPageTarget>,
    forward_history: Vec<NavigationPageTarget>,
    last_local: NavigationPageTarget,
    overlay: Option<NavigationOverlay>,
    overlay_history: Vec<Option<NavigationOverlay>>,
    menu_open: bool,
    settings_section: SettingsSection,
    settings_anchor: Option<String>,
    settings_revision: u64,
    appearance_tab: AppearanceWorkspaceTab,
    appearance_revision: u64,
    theme_studio_domain: ThemeStudioDomain,
    login_profile_mode: bool,
    login_provider_id: Option<String>,
    page_order: Vec<String>,
    motion_direction: PageMotionDirection,
    back_stack: BackStack,
    history_router: HistoryCommandRouter,
}

impl Default for NavigationController {
    fn default() -> Self {
        Self::new()
    }
}

impl NavigationController {
    /// Creates a fresh controller positioned on Local Home (`dashboard`).
    pub fn new() -> Self {
        let default_order = builtin_navigation_pages()
            .into_iter()
            .filter(|p| p.default_visible)
            .map(|p| p.id)
            .collect();
        Self {
            page_target: NavigationPageTarget::local_home(),
            history: Vec::new(),
            forward_history: Vec::new(),
            last_local: NavigationPageTarget::local_home(),
            overlay: None,
            overlay_history: Vec::new(),
            menu_open: false,
            settings_section: SettingsSection::Overview,
            settings_anchor: None,
            settings_revision: 0,
            appearance_tab: AppearanceWorkspaceTab::Adjust,
            appearance_revision: 0,
            theme_studio_domain: ThemeStudioDomain::Presets,
            login_profile_mode: false,
            login_provider_id: None,
            page_order: default_order,
            motion_direction: PageMotionDirection::PageDown,
            back_stack: BackStack::default(),
            history_router: HistoryCommandRouter::default(),
        }
    }

    /// Updates cached sidebar order used to infer Up vs Down spatial transitions.
    pub fn set_page_order(&mut self, order: Vec<String>) {
        self.page_order = order;
    }

    /// Current primary page target.
    pub fn page_target(&self) -> &NavigationPageTarget {
        &self.page_target
    }

    /// Active top-level overlay, if any.
    pub fn overlay(&self) -> Option<NavigationOverlay> {
        self.overlay
    }

    /// Current stacked overlays underneath the top overlay.
    pub fn overlay_history(&self) -> &[Option<NavigationOverlay>] {
        &self.overlay_history
    }

    /// Last directional page transition classification.
    pub fn motion_direction(&self) -> PageMotionDirection {
        self.motion_direction
    }

    /// Current settings section and deep-link anchor.
    pub fn settings_target(&self) -> (SettingsSection, Option<&str>, u64) {
        (
            self.settings_section,
            self.settings_anchor.as_deref(),
            self.settings_revision,
        )
    }

    /// Current Appearance workspace tab.
    pub fn appearance_tab(&self) -> AppearanceWorkspaceTab {
        self.appearance_tab
    }

    /// Accesses the internal LIFO in-page back handler stack.
    pub fn back_stack_mut(&mut self) -> &mut BackStack {
        &mut self.back_stack
    }

    /// Returns `true` when backing out of a page is currently available (no foreground overlay blocking).
    pub fn can_go_back_page(&self) -> bool {
        !self.history.is_empty() && self.overlay.is_none()
    }

    /// Returns `true` when going forward to a backed-out page is available.
    pub fn can_go_forward_page(&self) -> bool {
        !self.forward_history.is_empty() && self.overlay.is_none()
    }

    fn compute_motion(
        &self,
        next: &NavigationPageTarget,
        history_dir: Option<HistoryDirection>,
    ) -> PageMotionDirection {
        if let Some(dir) = history_dir {
            return match dir {
                HistoryDirection::Back => PageMotionDirection::PageBack,
                HistoryDirection::Forward => PageMotionDirection::PageForward,
            };
        }
        if matches!(
            next,
            NavigationPageTarget::Local {
                filter: Some(_),
                ..
            }
        ) {
            return PageMotionDirection::PageForward;
        }
        if let (
            NavigationPageTarget::Local {
                category: from_cat,
                filter: Some(_),
            },
            NavigationPageTarget::Local {
                category: to_cat,
                filter: None,
            },
        ) = (&self.page_target, next)
            && (from_cat == to_cat || (from_cat == "aggregate" && to_cat == "playlists"))
        {
            return PageMotionDirection::PageBack;
        }
        let from_id = self.page_target.target_id();
        let to_id = next.target_id();
        let before = self.page_order.iter().position(|id| id == &from_id);
        let after = self.page_order.iter().position(|id| id == &to_id);
        match (before, after) {
            (Some(b), Some(a)) if a < b => PageMotionDirection::PageUp,
            _ => PageMotionDirection::PageDown,
        }
    }

    /// Navigates to `target`, closing active overlays and clearing forward history.
    pub fn navigate(&mut self, target: NavigationPageTarget, reset_history: bool) {
        self.motion_direction = self.compute_motion(&target, None);
        if matches!(&self.page_target, NavigationPageTarget::Local { .. }) {
            self.last_local = self.page_target.clone();
        }
        self.forward_history.clear();
        if reset_history {
            self.history.clear();
        } else if self.page_target != target {
            self.history.push(self.page_target.clone());
            if self.history.len() > MAX_NAVIGATION_HISTORY {
                let excess = self.history.len() - MAX_NAVIGATION_HISTORY;
                self.history.drain(..excess);
            }
        }
        self.page_target = target;
        self.overlay_history.clear();
        self.overlay = None;
    }

    /// Opens an overlay above the page without mutating underlying page history.
    pub fn open_overlay(&mut self, key: NavigationOverlay) {
        let key = if key == NavigationOverlay::Theme {
            self.appearance_tab = AppearanceWorkspaceTab::Studio;
            NavigationOverlay::Appearance
        } else {
            key
        };
        if self.overlay == Some(key) {
            return;
        }
        self.overlay_history.push(self.overlay);
        self.overlay = Some(key);
    }

    /// Closes `key` if it is currently the active top overlay, restoring the previous overlay if any.
    pub fn close_overlay(&mut self, key: NavigationOverlay) -> bool {
        let key = if key == NavigationOverlay::Theme {
            NavigationOverlay::Appearance
        } else {
            key
        };
        if self.overlay != Some(key) {
            return false;
        }
        self.overlay = self.overlay_history.pop().flatten();
        true
    }

    /// Navigates to Settings at `section` and optional deep-link `anchor`.
    pub fn open_settings(&mut self, raw_section: &str, anchor: Option<&str>) {
        let (sec, legacy_anchor) = normalize_settings_section(raw_section);
        self.settings_section = sec;
        self.settings_anchor = anchor
            .map(str::to_string)
            .or_else(|| legacy_anchor.map(str::to_string));
        self.settings_revision += 1;
        self.open_overlay(NavigationOverlay::Settings);
    }

    /// Opens Appearance workspace (resuming retained stack entry without pushing duplicates).
    pub fn open_appearance(&mut self, tab: Option<AppearanceWorkspaceTab>) {
        if let Some(explicit_tab) = tab {
            self.appearance_tab = explicit_tab;
            self.appearance_revision += 1;
        } else if self.overlay != Some(NavigationOverlay::Appearance)
            && !self
                .overlay_history
                .contains(&Some(NavigationOverlay::Appearance))
        {
            self.appearance_tab = AppearanceWorkspaceTab::Adjust;
            self.appearance_revision += 1;
        }

        if let Some(pos) = self
            .overlay_history
            .iter()
            .rposition(|o| *o == Some(NavigationOverlay::Appearance))
        {
            self.overlay_history.truncate(pos);
            self.overlay = Some(NavigationOverlay::Appearance);
        } else {
            self.open_overlay(NavigationOverlay::Appearance);
        }
    }

    /// Opens the login / profile overlay.
    pub fn open_login(&mut self, provider_id: Option<&str>, profile_mode: bool) {
        self.login_profile_mode = profile_mode;
        self.login_provider_id = provider_id.map(str::to_string);
        self.open_overlay(NavigationOverlay::Login);
    }

    /// Steps backward through (1) LIFO `BackStack`, (2) active foreground `overlay`, or (3) page history.
    pub fn go_back(&mut self) -> bool {
        if self.back_stack.pop().is_some() {
            return true;
        }
        if let Some(active_overlay) = self.overlay {
            return self.close_overlay(active_overlay);
        }
        let Some(prev) = self.history.pop() else {
            return false;
        };
        self.motion_direction = self.compute_motion(&prev, Some(HistoryDirection::Back));
        self.forward_history.push(self.page_target.clone());
        if self.forward_history.len() > MAX_NAVIGATION_HISTORY {
            let excess = self.forward_history.len() - MAX_NAVIGATION_HISTORY;
            self.forward_history.drain(..excess);
        }
        self.page_target = prev;
        true
    }

    /// Steps forward in page history (returns `false` when blocked by a foreground overlay).
    pub fn go_forward(&mut self) -> bool {
        if self.overlay.is_some() {
            return false;
        }
        let Some(next) = self.forward_history.pop() else {
            return false;
        };
        self.motion_direction = self.compute_motion(&next, Some(HistoryDirection::Forward));
        self.history.push(self.page_target.clone());
        if self.history.len() > MAX_NAVIGATION_HISTORY {
            let excess = self.history.len() - MAX_NAVIGATION_HISTORY;
            self.history.drain(..excess);
        }
        self.page_target = next;
        true
    }

    /// Routes an AppCommand or side mouse button through [`HistoryCommandRouter`] with 80 ms dedupe.
    pub fn dispatch_history_command(&mut self, direction: HistoryDirection, now_ms: i64) -> bool {
        let controller_ptr = self as *mut Self;
        let router = &mut self.history_router as *mut HistoryCommandRouter;
        // SAFETY: `self` is exclusively borrowed and `history_router` fields are disjoint from
        // navigation stack fields mutated inside `go_back` / `go_forward`.
        unsafe {
            (*router).run_with(direction, now_ms, |dir| match dir {
                HistoryDirection::Back => (*controller_ptr).go_back(),
                HistoryDirection::Forward => (*controller_ptr).go_forward(),
            })
        }
    }

    /// Exports current navigation state for session persistence.
    pub fn snapshot_session(&self) -> NavigationSessionDocument {
        NavigationSessionDocument {
            version: 1,
            page_target: self.page_target.clone(),
            history: self.history.clone(),
            last_local: self.last_local.clone(),
            overlay: self.overlay,
            overlay_history: self.overlay_history.clone(),
            menu_open: self.menu_open,
            settings_section: self.settings_section,
            theme_studio_domain: self.theme_studio_domain,
            appearance_tab: self.appearance_tab,
            login_profile_mode: self.login_profile_mode,
            login_provider_id: self.login_provider_id.clone(),
        }
    }

    /// Restores a previously saved navigation session, migrating legacy `Theme` overlays to `Appearance`.
    pub fn restore_session(&mut self, saved: NavigationSessionDocument) {
        self.page_target = saved.page_target;
        self.history = saved.history;
        self.forward_history.clear();
        self.last_local = saved.last_local;
        let migrate = |ov: Option<NavigationOverlay>| match ov {
            Some(NavigationOverlay::Theme) => Some(NavigationOverlay::Appearance),
            other => other,
        };
        let had_theme = saved.overlay == Some(NavigationOverlay::Theme)
            || saved
                .overlay_history
                .contains(&Some(NavigationOverlay::Theme));
        self.overlay_history = saved.overlay_history.into_iter().map(migrate).collect();
        self.overlay = migrate(saved.overlay);
        self.appearance_tab = if had_theme {
            AppearanceWorkspaceTab::Studio
        } else {
            saved.appearance_tab
        };
        if let NavigationPageTarget::Plugin { ref page } = self.page_target
            && page.plugin_id == "com.twilightecho.tool.theme-workshop"
            && page.id == "theme-workshop"
        {
            self.page_target = self
                .history
                .pop()
                .unwrap_or_else(|| self.last_local.clone());
            self.appearance_tab = AppearanceWorkspaceTab::Workshop;
            if self.overlay.is_none() {
                self.overlay = Some(NavigationOverlay::Appearance);
                self.overlay_history = vec![None];
            } else if self.overlay != Some(NavigationOverlay::Appearance)
                && !self
                    .overlay_history
                    .contains(&Some(NavigationOverlay::Appearance))
            {
                self.overlay_history
                    .insert(0, Some(NavigationOverlay::Appearance));
            }
        }
        self.menu_open = saved.menu_open;
        self.settings_section = saved.settings_section;
        self.theme_studio_domain = saved.theme_studio_domain;
        self.login_profile_mode = saved.login_profile_mode;
        self.login_provider_id = saved.login_provider_id;
    }
}

/// Searchable fine-grained entry in the Settings index (`SETTINGS_SEARCH_INDEX`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSearchEntry {
    pub id: String,
    pub section: SettingsSection,
    pub title: String,
    pub terms: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disclosure_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_id: Option<String>,
}

/// Returns all built-in Settings search entries with relocated sections already applied.
pub fn builtin_settings_search_index() -> Vec<SettingsSearchEntry> {
    let entries = vec![
        (
            "audio-restart",
            SettingsSection::Playback,
            "重启音频引擎",
            "音频 故障排除 没声音 无声 卡住 恢复 引擎 重启 audio troubleshooting restart engine",
            None,
        ),
        (
            "windows-audio-restart",
            SettingsSection::Playback,
            "重启 Windows 音频服务",
            "系统 Windows 音频 服务 故障排除 管理员 没声音 恢复 restart audio services",
            None,
        ),
        (
            "appearance-workspace",
            SettingsSection::Appearance,
            "外观工作区",
            "外观 新版 主题 制作 插件 工坊 预览 2D 3D",
            None,
        ),
        (
            "audio-device",
            SettingsSection::Playback,
            "输出设备",
            "声音 输出设备 耳机 音箱 解码器 声卡 没有声音 audio device 系统默认",
            None,
        ),
        (
            "library-folders",
            SettingsSection::Library,
            "扫描文件夹",
            "媒体库 下载 缓存 存储 媒体库 文件夹 目录 扫描 添加 本地 音乐 库 扫描文件夹",
            None,
        ),
        (
            "genre-separators",
            SettingsSection::Library,
            "流派分隔符",
            "媒体库 下载 缓存 存储 genre separator 标签 分隔 元数据 流派分隔符",
            Some("scan-diagnostics"),
        ),
        (
            "metadata-new-imports",
            SettingsSection::Library,
            "自动补全新入库资料",
            "本地 流媒体 音乐库 自动识别 新入库 隐私",
            Some("music-metadata"),
        ),
        (
            "metadata-history",
            SettingsSection::Library,
            "回填已有音乐库资料",
            "音乐库 历史 回填 补全 介绍 识别",
            Some("music-metadata"),
        ),
        (
            "metadata-language",
            SettingsSection::Library,
            "资料首选语言",
            "艺人 歌手 专辑 介绍 简体 繁体 中文 英文",
            Some("music-metadata"),
        ),
        (
            "metadata-ncm-fallback",
            SettingsSection::Library,
            "网易云资料兜底",
            "网易云 歌手 艺人 头像 图片 简介 本地 缓存",
            Some("music-metadata"),
        ),
        (
            "metadata-acoustid",
            SettingsSection::Library,
            "AcoustID 音频指纹",
            "AcoustID 指纹 听歌识曲 识别 MusicBrainz 账号 关联",
            Some("music-metadata"),
        ),
        (
            "metadata-sources",
            SettingsSection::Library,
            "资料源",
            "音乐库 MusicBrainz Wikipedia 平台 许可 介绍 补全",
            Some("music-metadata"),
        ),
        (
            "watch-library",
            SettingsSection::Library,
            "实时监控文件夹变动",
            "媒体库 下载 缓存 存储 watch 监控 文件夹 自动 同步 媒体库 监听 实时监控文件夹变动",
            None,
        ),
        (
            "lyrics-fallback",
            SettingsSection::Lyrics,
            "在线歌词回退 (LRCLIB)",
            "歌词 桌面歌词 歌词 lyric 回退 provider LRCLIB 在线 搜索 在线歌词回退 (LRCLIB)",
            None,
        ),
        (
            "watcher-status",
            SettingsSection::Library,
            "媒体库监控状态",
            "媒体库 下载 缓存 存储 watcher 状态 监控 监听 文件夹 降级 媒体库监控状态",
            Some("scan-diagnostics"),
        ),
        (
            "library-rescan",
            SettingsSection::Library,
            "完整重扫",
            "媒体库 下载 缓存 存储 rescan 重扫 扫描 元数据 封面 刷新 媒体库 完整重扫",
            Some("scan-diagnostics"),
        ),
        (
            "check-login",
            SettingsSection::Connections,
            "启动时检查网易云登录",
            "连接 控制 快捷键 集成 网络 代理 网易云 ncm 登录 检查 启动 账号 启动时检查网易云登录",
            None,
        ),
        (
            "ncm-listening-sync",
            SettingsSection::Connections,
            "同步听歌记录到网易云",
            "网易云 ncm 同步 听歌 记录 历史 时长 scrobble 打卡 最近播放 排行",
            None,
        ),
        (
            "system-media",
            SettingsSection::Connections,
            "原生媒体控制 (SMTC)",
            "连接 控制 快捷键 集成 网络 代理 smtc 媒体控制 系统 媒体键 集成 windows 原生媒体控制 (SMTC)",
            None,
        ),
        (
            "taskbar-controls",
            SettingsSection::Connections,
            "任务栏缩略图按钮",
            "连接 控制 快捷键 集成 网络 代理 任务栏 taskbar 缩略图 thumbar 上一首 播放 暂停 下一首",
            None,
        ),
        (
            "discord",
            SettingsSection::Connections,
            "Discord Rich Presence",
            "连接 控制 快捷键 集成 网络 代理 discord 状态 展示 集成 社交 游戏",
            Some("external-connections"),
        ),
        (
            "remote-control",
            SettingsSection::Connections,
            "局域网远程控制",
            "连接 控制 快捷键 集成 网络 代理 远程 遥控 局域网 手机 控制 投送 DLNA",
            Some("external-connections"),
        ),
        (
            "remote-pairing",
            SettingsSection::Connections,
            "配对 PIN / 访问地址",
            "连接 控制 快捷键 集成 网络 代理 pin 配对 访问 地址 远程 安全",
            Some("external-connections"),
        ),
        (
            "track-activation",
            SettingsSection::Overview,
            "歌曲列表播放方式",
            "通用 常规 语言 启动 窗口 操作 单击 双击 播放 列表 操作 习惯 激活",
            None,
        ),
        (
            "frontend-edition",
            SettingsSection::Overview,
            "界面风格",
            "通用 常规 界面 风格 新版 经典版 旧版 前端 切换 外观 布局",
            None,
        ),
        (
            "welcome-screen",
            SettingsSection::Overview,
            "欢迎页",
            "通用 常规 欢迎 开场 动画 欢迎页 重新观看 新版 经典版",
            None,
        ),
        (
            "home-page-mode",
            SettingsSection::Overview,
            "首页内容模式",
            "通用 常规 语言 启动 窗口 操作 主页 首页 内容 模式 本地 流媒体 在线 自动",
            None,
        ),
        (
            "launch-at-login",
            SettingsSection::Overview,
            "开机自动启动",
            "通用 常规 语言 启动 窗口 操作 开机 启动 自启 登录 自动启动 launch at login",
            None,
        ),
        (
            "close-window",
            SettingsSection::Overview,
            "关闭主窗口时",
            "通用 常规 语言 启动 窗口 操作 关闭 主窗口 最小化 托盘 退出 行为 窗口 迷你播放器",
            None,
        ),
        (
            "mini-taskbar",
            SettingsSection::Interface,
            "迷你播放器显示在任务栏",
            "外观 主题 界面 迷你播放器 mini player 任务栏 taskbar 悬浮窗 独立窗口",
            Some("mini-player"),
        ),
        (
            "onboarding",
            SettingsSection::Overview,
            "欢迎向导",
            "通用 常规 语言 启动 窗口 操作 向导 欢迎 onboarding 首次 引导 播放器形态",
            None,
        ),
        (
            "settings-backup",
            SettingsSection::System,
            "设置备份",
            "系统 性能 备份 关于 版本 更新 备份 backup 导出 导入 恢复 设置",
            None,
        ),
        (
            "reset-settings",
            SettingsSection::System,
            "按分组恢复默认",
            "系统 性能 备份 关于 版本 更新 恢复 默认 重置 reset 分组",
            None,
        ),
        (
            "plugin-settings",
            SettingsSection::System,
            "插件设置",
            "系统 性能 备份 关于 版本 更新 插件 plugin 面板 设置 扩展",
            Some("plugin-settings"),
        ),
        (
            "developer-mode",
            SettingsSection::System,
            "开发者模式",
            "系统 性能 备份 关于 版本 更新 开发者 开发 模式 developer dev debug 调试 插件 目录",
            Some("developer-options"),
        ),
        (
            "proxy-mode",
            SettingsSection::Connections,
            "代理模式",
            "连接 控制 快捷键 集成 网络 代理 代理 proxy 模式 网络 系统 关闭",
            Some("network-proxy"),
        ),
        (
            "proxy-host",
            SettingsSection::Connections,
            "代理地址",
            "连接 控制 快捷键 集成 网络 代理 代理 proxy 地址 host 服务器",
            Some("network-proxy"),
        ),
        (
            "proxy-port",
            SettingsSection::Connections,
            "代理端口",
            "连接 控制 快捷键 集成 网络 代理 代理 proxy 端口 port",
            Some("network-proxy"),
        ),
        (
            "proxy-fallback",
            SettingsSection::Connections,
            "代理失败时允许直连",
            "连接 控制 快捷键 集成 网络 代理 代理 proxy 直连 fallback 失败 回退",
            Some("network-proxy"),
        ),
        (
            "audio-output",
            SettingsSection::Playback,
            "输出模式",
            "播放 输出 引擎 DSP 音效 输出 output 设备 音频 模式 声卡 输出模式",
            Some("output-advanced"),
        ),
        (
            "dsd-output-mode",
            SettingsSection::Playback,
            "DSD 直通路由",
            "播放 输出 引擎 DSP 音效 dsd 直通 路由 sacd 采样 原始",
            Some("dsd-routing"),
        ),
        (
            "exclusive-mode",
            SettingsSection::Playback,
            "独占模式",
            "播放 输出 引擎 DSP 音效 独占 exclusive 输出 设备 绕过 混音 独占模式",
            Some("output-advanced"),
        ),
        (
            "exclusive-release",
            SettingsSection::Playback,
            "独占模式自动启停",
            "播放 输出 引擎 DSP 音效 独占 exclusive 自动 启停 暂停 释放 声卡 设备",
            Some("output-advanced"),
        ),
        (
            "software-volume",
            SettingsSection::Playback,
            "软件音量",
            "播放 输出 引擎 DSP 音效 音量 削波 clip 保护 响度 安全",
            Some("output-advanced"),
        ),
        (
            "autoMixMode",
            SettingsSection::Playback,
            "Twilight AutoMix",
            "播放 混音 智能过渡 automix 自然 natural DJ 分轨",
            Some("playback-transitions"),
        ),
        (
            "gapless",
            SettingsSection::Playback,
            "无缝播放",
            "播放 输出 引擎 DSP 音效 无缝 播放 gapless 间隙 连续 歌曲 交叉淡化 crossfade",
            Some("playback-transitions"),
        ),
        (
            "playback-resume",
            SettingsSection::Playback,
            "启动时恢复播放",
            "播放 输出 引擎 DSP 音效 恢复 播放 resume 上次 曲目 位置 启动",
            None,
        ),
        (
            "previous-action",
            SettingsSection::Playback,
            "上一首按钮行为",
            "播放 输出 引擎 DSP 音效 上一首 按钮 重播 重放 回到 开头 previous restart",
            None,
        ),
        (
            "sleep-timer",
            SettingsSection::Playback,
            "睡眠定时器",
            "播放 输出 引擎 DSP 音效 睡眠 定时 sleep timer 停止 播放 计时",
            None,
        ),
        (
            "streaming-quality",
            SettingsSection::Playback,
            "网易云播放音质",
            "播放 输出 引擎 DSP 音效 网易云 ncm 音质 无损 hi-res lossless 标准",
            None,
        ),
        (
            "advanced-engine-parameters",
            SettingsSection::Playback,
            "高级引擎参数",
            "播放 输出 引擎 DSP 音效 引擎 engine buffer 缓冲 采样率 位深 高级",
            Some("advanced-engine-parameters"),
        ),
        (
            "wasapi-push",
            SettingsSection::Playback,
            "WASAPI 独占推送模式",
            "播放 输出 引擎 DSP 音效 wasapi 独占 推送 模式 windows 输出",
            Some("advanced-engine-parameters"),
        ),
        (
            "dsp-master",
            SettingsSection::Playback,
            "DSP 音效",
            "DSP 数字音效 主开关 启用 旁路 播放 音频处理",
            None,
        ),
        (
            "clip-guard",
            SettingsSection::Playback,
            "防破音保护",
            "播放 输出 引擎 DSP 音效 防破音 clip guard 保护 削波 响度",
            Some("output-advanced"),
        ),
        (
            "volume-normalization",
            SettingsSection::Playback,
            "音量标准化 (ReplayGain / Loudnorm)",
            "播放 输出 引擎 DSP 音效 replaygain loudnorm 音量 标准化 响度 增益",
            Some("dsp-details"),
        ),
        (
            "replaygain-preamp",
            SettingsSection::Playback,
            "Preamp",
            "播放 输出 引擎 DSP 音效 preamp 增益 前置 音量 标准化",
            Some("dsp-details"),
        ),
        (
            "replaygain-fallback",
            SettingsSection::Playback,
            "Fallback Gain",
            "播放 输出 引擎 DSP 音效 fallback gain 增益 回退 音量",
            Some("dsp-details"),
        ),
        (
            "replaygain-clip",
            SettingsSection::Playback,
            "ReplayGain Clip",
            "播放 输出 引擎 DSP 音效 replaygain clip 削波 限制 增益",
            Some("dsp-details"),
        ),
        (
            "parametric-eq",
            SettingsSection::Playback,
            "Parametric EQ",
            "播放 输出 引擎 DSP 音效 eq 均衡 均衡器 parametric 频率 增益",
            Some("dsp-details"),
        ),
        (
            "crossfeed",
            SettingsSection::Playback,
            "耳机交叉馈电 (Crossfeed)",
            "播放 输出 引擎 DSP 音效 crossfeed 交叉 馈电 耳机 声场 空间",
            Some("dsp-details"),
        ),
        (
            "crossfeed-delay",
            SettingsSection::Playback,
            "Crossfeed Delay",
            "播放 输出 引擎 DSP 音效 crossfeed delay 延迟 交叉 馈电",
            Some("dsp-details"),
        ),
        (
            "crossfeed-cutoff",
            SettingsSection::Playback,
            "Crossfeed Cutoff",
            "播放 输出 引擎 DSP 音效 crossfeed cutoff 截止 频率 交叉 馈电",
            Some("dsp-details"),
        ),
        (
            "vst3-enabled",
            SettingsSection::Playback,
            "启用 VST3 宿主",
            "播放 输出 引擎 DSP 音效 vst3 宿主 插件 启用 效果器 host",
            Some("vst3-settings"),
        ),
        (
            "vst3-paths",
            SettingsSection::Playback,
            "VST3 搜索目录",
            "播放 输出 引擎 DSP 音效 vst3 搜索 目录 插件 扫描 路径",
            Some("vst3-settings"),
        ),
        (
            "vst3-catalog",
            SettingsSection::Playback,
            "插件目录状态",
            "播放 输出 引擎 DSP 音效 插件 目录 状态 vst3 扫描 检测",
            Some("vst3-settings"),
        ),
        (
            "cache-directory",
            SettingsSection::Storage,
            "缓存目录",
            "媒体库 下载 缓存 存储 缓存 目录 cache 路径 存储 位置",
            None,
        ),
        (
            "cache-cover",
            SettingsSection::Storage,
            "封面缓存",
            "媒体库 下载 缓存 存储 封面 cover 缓存 图片 清除",
            Some("cache-details"),
        ),
        (
            "cache-lyrics",
            SettingsSection::Storage,
            "歌词缓存",
            "媒体库 下载 缓存 存储 歌词 lyric 缓存 清除",
            Some("cache-details"),
        ),
        (
            "cache-metadata",
            SettingsSection::Storage,
            "歌曲信息缓存",
            "媒体库 下载 缓存 存储 元数据 metadata 缓存 清除",
            Some("cache-details"),
        ),
        (
            "cache-audio",
            SettingsSection::Storage,
            "流媒体音频缓存",
            "媒体库 下载 缓存 存储 流媒体 音频 缓存 streaming 缓存策略",
            Some("cache-details"),
        ),
        (
            "bpm-analysis",
            SettingsSection::Playback,
            "BPM 自动分析",
            "播放 输出 引擎 DSP 音效 bpm 分析 自动 节奏 扫描",
            Some("playback-transitions"),
        ),
        (
            "cache-bpm",
            SettingsSection::Storage,
            "BPM 分析缓存",
            "媒体库 下载 缓存 存储 bpm 分析 缓存 清除",
            Some("cache-details"),
        ),
        (
            "cache-loudness",
            SettingsSection::Storage,
            "Loudnorm / 响度分析缓存",
            "媒体库 下载 缓存 存储 loudnorm 响度 分析 缓存 清除",
            Some("cache-details"),
        ),
        (
            "cache-usage",
            SettingsSection::Storage,
            "缓存占用",
            "媒体库 下载 缓存 存储 缓存 占用 大小 清理 清空 释放 空间",
            None,
        ),
        (
            "hardware-acceleration",
            SettingsSection::System,
            "硬件加速",
            "系统 性能 备份 关于 版本 更新 硬件 加速 gpu 渲染 显卡 性能",
            None,
        ),
        (
            "window-transparency",
            SettingsSection::Appearance,
            "系统窗口透明",
            "外观 主题 界面 窗口 透明 透明度 毛玻璃 玻璃 背景",
            Some("window-transparency-details"),
        ),
        (
            "window-surface-opacity",
            SettingsSection::Appearance,
            "背景表面不透明度",
            "外观 主题 界面 表面 不透明度 opacity 透明度 窗口",
            Some("window-transparency-details"),
        ),
        (
            "window-surface-blur",
            SettingsSection::Appearance,
            "背景表面模糊度",
            "外观 主题 界面 表面 模糊 blur 毛玻璃 窗口",
            Some("window-transparency-details"),
        ),
        (
            "window-card-opacity",
            SettingsSection::Appearance,
            "卡片不透明度",
            "外观 主题 界面 卡片 不透明度 opacity 透明度",
            Some("window-transparency-details"),
        ),
        (
            "window-card-blur",
            SettingsSection::Appearance,
            "卡片模糊度",
            "外观 主题 界面 卡片 模糊 blur 毛玻璃",
            Some("window-transparency-details"),
        ),
        (
            "theme-studio",
            SettingsSection::Appearance,
            "自定义主题",
            "外观 主题 theme 编辑器 自定义 皮肤 TEP 导出 素材 图层 蒙版",
            Some("theme-customization"),
        ),
        (
            "color-mode",
            SettingsSection::Appearance,
            "主题模式",
            "外观 主题 界面 主题 模式 浅色 深色 系统 亮色 暗色",
            None,
        ),
        (
            "motion",
            SettingsSection::Appearance,
            "界面动效",
            "外观 主题 界面 动效 动画 减少动画 motion 特效 过渡",
            None,
        ),
        (
            "accent-light",
            SettingsSection::Appearance,
            "浅色强调色",
            "外观 主题 界面 强调色 accent 浅色 颜色 主题",
            Some("theme-customization"),
        ),
        (
            "accent-dark",
            SettingsSection::Appearance,
            "深色强调色",
            "外观 主题 界面 强调色 accent 深色 颜色 主题",
            Some("theme-customization"),
        ),
        (
            "background-editor",
            SettingsSection::Appearance,
            "背景与界面材质",
            "外观 主题 界面 背景 自定义 壁纸 图片 封面 材质",
            None,
        ),
        (
            "cover-theme",
            SettingsSection::Appearance,
            "封面主题色",
            "外观 主题 界面 封面 主题色 cover 颜色 专辑",
            None,
        ),
        (
            "global-font",
            SettingsSection::Appearance,
            "界面字体",
            "外观 主题 界面 字体 font typography 排版 全局 霞鹜文楷 更纱黑体",
            None,
        ),
        (
            "font-rendering",
            SettingsSection::Appearance,
            "文字渲染",
            "外观 主题 界面 字体 清晰 平滑 发虚 模糊 渲染 笔画 font rendering crisp",
            None,
        ),
        (
            "ui-density",
            SettingsSection::Appearance,
            "界面密度",
            "外观 主题 界面 密度 ui density 排版 紧凑 宽松",
            None,
        ),
        (
            "playing-lyrics",
            SettingsSection::Lyrics,
            "播放页歌词",
            "歌词 桌面歌词 歌词 lyric 样式 高亮 逐字 显示",
            None,
        ),
        (
            "lyrics-word-highlight",
            SettingsSection::Lyrics,
            "逐字高亮",
            "歌词 桌面歌词 逐字 高亮 歌词 卡拉ok 同步",
            None,
        ),
        (
            "player-bar-mode",
            SettingsSection::Interface,
            "播放条形态",
            "外观 主题 界面 播放条 播放栏 playbar 迷你 mini 标准 紧凑 compact",
            None,
        ),
        (
            "player-page-mode",
            SettingsSection::Interface,
            "播放页形态",
            "外观 主题 界面 播放页 播放条 playbar 迷你 mini 紧凑 compact now playing",
            Some("player-bar-behavior-details"),
        ),
        (
            "player-bar-layout",
            SettingsSection::Interface,
            "播放条按钮编排",
            "外观 主题 界面 按钮 编排 排列 顺序 布局 槽位 自定义",
            Some("player-bar-layout-details"),
        ),
        (
            "player-bar-visibility",
            SettingsSection::Interface,
            "播放条可见性",
            "外观 主题 界面 可见性 常显 自动隐藏 完全隐藏 隐藏播放条",
            None,
        ),
        (
            "player-page-visibility",
            SettingsSection::Interface,
            "播放页可见性",
            "外观 主题 界面 播放页 可见性 自动隐藏 完全隐藏 now playing",
            Some("player-bar-behavior-details"),
        ),
        (
            "desktop-enabled",
            SettingsSection::Lyrics,
            "启用桌面歌词",
            "歌词 桌面歌词 启用 开关 显示 歌词",
            None,
        ),
        (
            "desktop-font",
            SettingsSection::Lyrics,
            "歌词字体 (Font Family)",
            "歌词 桌面歌词 字体 font family 霞鹜文楷 更纱黑体",
            None,
        ),
        (
            "desktop-font-size",
            SettingsSection::Lyrics,
            "字体大小 (Font Size)",
            "歌词 桌面歌词 字体 大小 font size 字号",
            None,
        ),
        (
            "desktop-font-weight",
            SettingsSection::Lyrics,
            "字体粗细 (Font Weight)",
            "歌词 桌面歌词 字体 粗细 font weight 加粗",
            None,
        ),
        (
            "desktop-outline",
            SettingsSection::Lyrics,
            "文字描边 (Text Outline)",
            "歌词 桌面歌词 描边 边框 outline stroke",
            None,
        ),
        (
            "desktop-lines",
            SettingsSection::Lyrics,
            "显示行数 (Display Lines)",
            "歌词 桌面歌词 行数 单行 双行 display lines",
            None,
        ),
        (
            "desktop-writing",
            SettingsSection::Lyrics,
            "文字排列 (Writing Mode)",
            "歌词 桌面歌词 横排 竖排 writing mode",
            None,
        ),
        (
            "desktop-palette",
            SettingsSection::Lyrics,
            "配色方案 (Palette)",
            "歌词 桌面歌词 配色 方案 落日晖 Twilight palette",
            None,
        ),
        (
            "desktop-align",
            SettingsSection::Lyrics,
            "对齐方式 (Alignment)",
            "歌词 桌面歌词 对齐 align 居左 居中 居右",
            None,
        ),
        (
            "desktop-on-top",
            SettingsSection::Lyrics,
            "始终置顶 (Always on Top)",
            "歌词 桌面歌词 置顶 always on top 窗口 顶层",
            None,
        ),
        (
            "desktop-locked",
            SettingsSection::Lyrics,
            "锁定并穿透点击 (Click Through)",
            "歌词 桌面歌词 锁定 鼠标 穿透 click through",
            None,
        ),
        (
            "desktop-translation",
            SettingsSection::Lyrics,
            "显示翻译",
            "歌词 桌面歌词 翻译 translation 双语",
            None,
        ),
        (
            "desktop-romanization",
            SettingsSection::Lyrics,
            "显示音译",
            "歌词 桌面歌词 音译 罗马音 romanization",
            None,
        ),
        (
            "local-shortcuts",
            SettingsSection::Hotkeys,
            "应用内快捷键",
            "快捷键 Ctrl+W 关闭窗口 Ctrl+K 命令面板 空格 播放 暂停",
            None,
        ),
        (
            "global-shortcuts",
            SettingsSection::Hotkeys,
            "全局快捷键",
            "连接 控制 快捷键 全局 系统 媒体键 后台 注册 global shortcuts",
            None,
        ),
        (
            "shortcut-status",
            SettingsSection::Hotkeys,
            "快捷键状态",
            "连接 控制 快捷键 状态 注册 冲突 检测",
            Some("shortcut-details"),
        ),
        (
            "shortcut-bindings",
            SettingsSection::Hotkeys,
            "自定义组合键",
            "连接 控制 快捷键 自定义 组合键 修改 绑定 录制",
            Some("shortcut-details"),
        ),
        (
            "media-keys",
            SettingsSection::Hotkeys,
            "系统媒体键",
            "连接 控制 快捷键 媒体键 media key 键盘 耳机 播放键",
            Some("shortcut-details"),
        ),
        (
            "app-version",
            SettingsSection::Updates,
            "版本信息",
            "系统 性能 备份 关于 版本 更新 version twilight echo",
            None,
        ),
        (
            "app-update",
            SettingsSection::Updates,
            "检查更新",
            "系统 性能 备份 关于 版本 更新 update 检查 下载",
            None,
        ),
        (
            "app-update-install",
            SettingsSection::Updates,
            "下载 / 安装更新",
            "系统 性能 备份 关于 版本 更新 下载 安装 github releases",
            None,
        ),
        (
            "project-support",
            SettingsSection::Updates,
            "支持项目发展",
            "系统 性能 备份 关于 版本 更新 赞助 支持 捐赠 开源",
            None,
        ),
        (
            "project-links",
            SettingsSection::Updates,
            "开源致谢与交流群",
            "系统 性能 备份 关于 版本 更新 开源 致谢 交流 社区 license",
            None,
        ),
        (
            "language",
            SettingsSection::Overview,
            "界面语言",
            "通用 常规 语言 启动 窗口 操作 语言 中文 英文 language locale",
            None,
        ),
        (
            "download-directory",
            SettingsSection::Storage,
            "下载目录",
            "媒体库 下载 缓存 存储 下载 目录 保存位置 文件夹",
            None,
        ),
        (
            "download-naming",
            SettingsSection::Storage,
            "下载文件命名",
            "媒体库 下载 缓存 存储 下载 文件名 命名 歌手 歌曲",
            None,
        ),
        (
            "download-metadata",
            SettingsSection::Storage,
            "内嵌歌曲信息与封面",
            "媒体库 下载 缓存 存储 下载 标签 metadata 封面",
            None,
        ),
        (
            "download-lyrics",
            SettingsSection::Storage,
            "同时保存歌词文件",
            "媒体库 下载 缓存 存储 下载 歌词 文件 lrc",
            None,
        ),
        (
            "personal-backup",
            SettingsSection::System,
            "个人数据备份与迁移",
            "系统 性能 备份 关于 版本 更新 备份 数据 曲库 歌单 队列 迁移",
            None,
        ),
        (
            "mini-player",
            SettingsSection::Interface,
            "迷你播放器",
            "外观 主题 界面 迷你 播放器 窗口 布局 mini",
            Some("mini-player"),
        ),
        (
            "compact-visualizer",
            SettingsSection::Interface,
            "歌词页底部动态频谱（仅紧凑形态）",
            "外观 主题 界面 频谱 底栏 性能 动态 可视化",
            None,
        ),
        (
            "dsd-compatible-route",
            SettingsSection::Playback,
            "DSD 兼容层路由",
            "播放 输出 引擎 DSP 音效 dsd asio 代理 兼容 直通",
            Some("dsd-routing"),
        ),
        (
            "playback-policy",
            SettingsSection::Playback,
            "连续播放策略",
            "播放 输出 引擎 DSP 音效 连续 原样 无缝 bit-perfect continuity",
            Some("playback-transitions"),
        ),
        (
            "buffer-size",
            SettingsSection::Playback,
            "缓冲大小",
            "播放 输出 引擎 DSP 音效 buffer size 缓冲 延迟",
            Some("advanced-engine-parameters"),
        ),
        (
            "channel-routing",
            SettingsSection::Playback,
            "声道路由",
            "播放 输出 引擎 DSP 音效 routing 声道 环绕 上混",
            Some("advanced-engine-parameters"),
        ),
        (
            "pcm-to-dsd",
            SettingsSection::Playback,
            "PCM 转 DSD",
            "播放 输出 引擎 DSP 音效 上采样 升频 pcm dsd sdm sigma delta",
            Some("dsd-routing"),
        ),
        (
            "pause-on-disconnect",
            SettingsSection::Playback,
            "输出设备断开时自动暂停",
            "播放 耳机 拔出 蓝牙 断开 暂停 disconnect headphone bluetooth pause",
            None,
        ),
        (
            "dynamic-island",
            SettingsSection::Interface,
            "灵动岛悬浮窗",
            "界面 灵动岛 悬浮窗 药丸 dynamic island overlay",
            None,
        ),
        (
            "telemetry-enabled",
            SettingsSection::System,
            "匿名使用统计",
            "系统 隐私 统计 遥测 匿名 telemetry analytics privacy",
            None,
        ),
    ];

    entries
        .into_iter()
        .map(
            |(id, section, title, terms, disclosure)| SettingsSearchEntry {
                id: id.to_string(),
                section,
                title: title.to_string(),
                terms: terms.to_string(),
                disclosure_id: disclosure.map(str::to_string),
                fallback_id: None,
            },
        )
        .collect()
}

/// Returns built-in Settings search entries localized for `locale`.
pub fn builtin_settings_search_index_for(locale: AppLocale) -> Vec<SettingsSearchEntry> {
    let mut entries = builtin_settings_search_index();
    if locale == AppLocale::ZhCn {
        return entries;
    }
    for entry in &mut entries {
        let en_title = match entry.id.as_str() {
            "audio-restart" => "Restart audio engine",
            "windows-audio-restart" => "Restart Windows audio services",
            "appearance-workspace" => "Appearance Workspace",
            "audio-device" => "Output device",
            "library-folders" => "Music folders",
            "genre-separators" => "Genre separators",
            "metadata-new-imports" => "Enrich metadata for new imports",
            "metadata-history" => "Backfill library metadata",
            "metadata-language" => "Preferred metadata language",
            "metadata-ncm-fallback" => "NetEase metadata fallback",
            "metadata-acoustid" => "AcoustID audio fingerprints",
            "metadata-sources" => "Metadata sources",
            "watch-library" => "Watch library folders",
            "lyrics-fallback" => "Online lyrics fallback (LRCLIB)",
            "watcher-status" => "Library watcher status",
            "library-rescan" => "Full library rescan",
            "check-login" => "Check NetEase login on startup",
            "ncm-listening-sync" => "Sync listening history to NetEase",
            "system-media" => "System Media Transport Controls (SMTC)",
            "taskbar-controls" => "Taskbar thumbnail controls",
            "discord" => "Discord Rich Presence",
            "remote-control" => "LAN remote control",
            "remote-pairing" => "Pairing PIN / Access URL",
            "track-activation" => "Track list activation",
            "frontend-edition" => "Interface style",
            "welcome-screen" => "Welcome screen",
            "home-page-mode" => "Home content mode",
            "launch-at-login" => "Launch at login",
            "close-window" => "When closing main window",
            "mini-taskbar" => "Show mini player in taskbar",
            "onboarding" => "Welcome wizard",
            "settings-backup" => "Settings backup",
            "reset-settings" => "Reset settings by section",
            "plugin-settings" => "Plugin settings",
            "developer-mode" => "Developer mode",
            "proxy-mode" => "Proxy mode",
            "proxy-host" => "Proxy host",
            "proxy-port" => "Proxy port",
            "proxy-fallback" => "Allow direct connection on proxy failure",
            "audio-output" => "Output mode",
            "dsd-output-mode" => "DSD passthrough routing",
            "exclusive-mode" => "Exclusive mode",
            "exclusive-release" => "Auto-release exclusive device",
            "software-volume" => "Software volume",
            "autoMixMode" => "Twilight AutoMix",
            "gapless" => "Gapless playback",
            "playback-resume" => "Resume playback on startup",
            "previous-action" => "Previous button behavior",
            "sleep-timer" => "Sleep timer",
            "streaming-quality" => "NetEase streaming quality",
            "advanced-engine-parameters" => "Advanced engine parameters",
            "wasapi-push" => "WASAPI exclusive push mode",
            "dsp-master" => "DSP effects",
            "clip-guard" => "Clip guard protection",
            "volume-normalization" => "Volume normalization (ReplayGain / Loudnorm)",
            "replaygain-preamp" => "Preamp",
            "replaygain-fallback" => "Fallback Gain",
            "replaygain-clip" => "ReplayGain Clip",
            "parametric-eq" => "Parametric EQ",
            "crossfeed" => "Headphone Crossfeed",
            "crossfeed-delay" => "Crossfeed Delay",
            "crossfeed-cutoff" => "Crossfeed Cutoff",
            "vst3-enabled" => "Enable VST3 host",
            "vst3-paths" => "VST3 search paths",
            "vst3-catalog" => "Plugin catalog status",
            "cache-directory" => "Cache directory",
            "cache-cover" => "Cover cache",
            "cache-lyrics" => "Lyrics cache",
            "cache-metadata" => "Track metadata cache",
            "cache-audio" => "Streaming audio cache",
            "bpm-analysis" => "Automatic BPM analysis",
            "cache-bpm" => "BPM analysis cache",
            "cache-loudness" => "Loudnorm / loudness analysis cache",
            "cache-usage" => "Cache usage",
            "hardware-acceleration" => "Hardware acceleration",
            "window-transparency" => "Window transparency",
            "window-surface-opacity" => "Surface opacity",
            "window-surface-blur" => "Surface blur",
            "window-card-opacity" => "Card opacity",
            "window-card-blur" => "Card blur",
            "theme-studio" => "Custom themes",
            "color-mode" => "Theme mode",
            "motion" => "Interface motion",
            "accent-light" => "Light accent color",
            "accent-dark" => "Dark accent color",
            "background-editor" => "Background & surface materials",
            "cover-theme" => "Cover-adaptive theme color",
            "global-font" => "Interface font",
            "font-rendering" => "Text rendering",
            "ui-density" => "UI density",
            "playing-lyrics" => "Now-playing lyrics",
            "lyrics-word-highlight" => "Word-by-word highlight",
            "player-bar-mode" => "Player bar style",
            "player-page-mode" => "Player page style",
            "player-bar-layout" => "Player bar layout",
            "player-bar-visibility" => "Player bar visibility",
            "player-page-visibility" => "Player page visibility",
            "desktop-enabled" => "Enable desktop lyrics",
            "desktop-font" => "Lyrics font family",
            "desktop-font-size" => "Lyrics font size",
            "desktop-font-weight" => "Lyrics font weight",
            "desktop-outline" => "Text outline",
            "desktop-lines" => "Display lines",
            "desktop-writing" => "Writing mode",
            "desktop-palette" => "Lyrics color palette",
            "desktop-align" => "Lyrics alignment",
            "desktop-on-top" => "Always on top",
            "desktop-locked" => "Lock & click-through",
            "desktop-translation" => "Show translation",
            "desktop-romanization" => "Show romanization",
            "local-shortcuts" => "In-app shortcuts",
            "global-shortcuts" => "Global shortcuts",
            "shortcut-status" => "Shortcut status",
            "shortcut-bindings" => "Custom keybindings",
            "media-keys" => "System media keys",
            "app-version" => "Version info",
            "app-update" => "Check for updates",
            "app-update-install" => "Download / install update",
            "project-support" => "Support the project",
            "project-links" => "Open-source acknowledgements & community",
            "language" => "Language",
            "download-directory" => "Download directory",
            "download-naming" => "Download filename template",
            "download-metadata" => "Embed metadata & cover art",
            "download-lyrics" => "Save lyrics sidecar file",
            "personal-backup" => "Personal data backup & migration",
            "mini-player" => "Mini Player",
            "compact-visualizer" => "Lyrics page bottom spectrum (Compact bar only)",
            "dsd-compatible-route" => "DSD compatibility routing",
            "playback-policy" => "Continuous playback policy",
            "buffer-size" => "Buffer size",
            "channel-routing" => "Channel routing",
            "pcm-to-dsd" => "PCM to DSD",
            "pause-on-disconnect" => "Pause when output disconnects",
            "dynamic-island" => "Dynamic Island overlay",
            "telemetry-enabled" => "Anonymous usage telemetry",
            _ => continue,
        };
        if !entry.terms.to_ascii_lowercase().contains(&en_title.to_ascii_lowercase()) {
            entry.terms.push(' ');
            entry.terms.push_str(en_title);
        }
        entry.title = en_title.to_string();
    }
    entries
}

/// Command palette display section group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandPaletteGroup {
    Operation,
    Song,
    Playlist,
    Settings,
}

impl CommandPaletteGroup {
    /// Localized Chinese label matching `CommandPalette.vue` (`操作` / `歌曲` / `歌单` / `设置`).
    pub const fn zh_label(self) -> &'static str {
        match self {
            Self::Operation => "操作",
            Self::Song => "歌曲",
            Self::Playlist => "歌单",
            Self::Settings => "设置",
        }
    }

    /// Localized group label via [`Translator`] or locale.
    pub fn label(self, locale: AppLocale) -> &'static str {
        match locale {
            AppLocale::ZhCn => self.zh_label(),
            AppLocale::EnUs => match self {
                Self::Operation => "Commands",
                Self::Song => "Tracks",
                Self::Playlist => "Playlists",
                Self::Settings => "Settings",
            },
        }
    }
}

/// Semantic target executed when an entry in [`CommandPaletteRegistry`] runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandPaletteTarget {
    TogglePlay,
    PreviousTrack,
    NextTrack,
    OpenNowPlaying,
    ShowDesktopLyrics,
    HideDesktopLyrics,
    OpenEqualizer,
    OpenDspRack,
    OpenSettings {
        section: SettingsSection,
        anchor: Option<String>,
    },
    OpenAppearance,
    OpenThemeStudio,
    OpenPlugins,
    OpenLogin,
    EnterAfterglow,
    OpenMiniPlayer,
    ToggleThemeTone,
    OpenShortcutCheatSheet,
    OpenQueueSessions,
    CyclePlaybackOrder,
    SaveQueueSession,
    UndoQueue,
    ClearQueue,
    OpenPage(NavigationPageTarget),
}

/// Action entry displayed and matched in the Command Palette (`Ctrl+K`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandPaletteAction {
    pub id: String,
    pub title: String,
    pub description: String,
    pub terms: String,
    pub group: CommandPaletteGroup,
    pub disabled_reason: Option<String>,
    pub target: CommandPaletteTarget,
}

/// Snapshot of runtime playback/queue state used to populate built-in Command Palette availability.
#[derive(Debug, Clone, Default)]
pub struct CommandPaletteContext {
    pub has_current_track: bool,
    pub current_track_title: Option<String>,
    pub playing: bool,
    pub loading: bool,
    pub lyrics_visible: bool,
    pub queue_len: usize,
    pub can_undo_queue: bool,
    pub undo_label: Option<String>,
    pub translator: Option<Translator>,
}

/// Registry constructing all 19 built-in commands + page launchers + Settings search entries.
pub struct CommandPaletteRegistry;

impl CommandPaletteRegistry {
    /// Builds the full list of Command Palette actions given current runtime context and active pages.
    pub fn build_actions(
        ctx: &CommandPaletteContext,
        pages: &[NavigationPageDefinition],
    ) -> Vec<CommandPaletteAction> {
        let locale = ctx.translator.map(|t| t.locale).unwrap_or(AppLocale::ZhCn);
        let mut actions = vec![
            CommandPaletteAction {
                id: "toggle-play".to_string(),
                title: if ctx.playing {
                    pick_locale(locale, "暂停播放", "Pause playback").to_string()
                } else {
                    pick_locale(locale, "播放 / 继续", "Play / Resume").to_string()
                },
                description: ctx.current_track_title.clone().unwrap_or_else(|| {
                    pick_locale(locale, "控制当前音频播放状态", "Control current audio playback")
                        .to_string()
                }),
                terms: "play pause toggle 播放 暂停 继续 停止".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (!ctx.has_current_track && ctx.queue_len == 0)
                    .then(|| pick_locale(locale, "当前队列为空", "Queue is empty").to_string()),
                target: CommandPaletteTarget::TogglePlay,
            },
            CommandPaletteAction {
                id: "previous-track".to_string(),
                title: pick_locale(locale, "上一首", "Previous track").to_string(),
                description: pick_locale(
                    locale,
                    "切换到队列中的上一首曲目",
                    "Switch to the previous track in the queue",
                )
                .to_string(),
                terms: "prev previous track 上一首 上一曲 重播".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (!ctx.has_current_track)
                    .then(|| pick_locale(locale, "当前没有歌曲", "No current track").to_string()),
                target: CommandPaletteTarget::PreviousTrack,
            },
            CommandPaletteAction {
                id: "next-track".to_string(),
                title: pick_locale(locale, "下一首", "Next track").to_string(),
                description: pick_locale(
                    locale,
                    "切换到队列中的下一首曲目",
                    "Switch to the next track in the queue",
                )
                .to_string(),
                terms: "next track skip 下一首 下一曲 切歌".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (ctx.queue_len == 0)
                    .then(|| pick_locale(locale, "当前队列为空", "Queue is empty").to_string()),
                target: CommandPaletteTarget::NextTrack,
            },
            CommandPaletteAction {
                id: "now-playing".to_string(),
                title: pick_locale(
                    locale,
                    "定位正在播放 / 打开播放页",
                    "Locate Now Playing / Open Player",
                )
                .to_string(),
                description: pick_locale(
                    locale,
                    "展开全屏播放页与滚动歌词",
                    "Expand full-screen player and scrolling lyrics",
                )
                .to_string(),
                terms: "now playing locate current track 正在播放 播放页 歌词".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (!ctx.has_current_track)
                    .then(|| pick_locale(locale, "当前没有歌曲", "No current track").to_string()),
                target: CommandPaletteTarget::OpenNowPlaying,
            },
            CommandPaletteAction {
                id: "lyrics".to_string(),
                title: pick_locale(locale, "显示桌面歌词", "Show desktop lyrics").to_string(),
                description: pick_locale(
                    locale,
                    "开启悬浮桌面歌词窗口",
                    "Open floating desktop lyrics window",
                )
                .to_string(),
                terms: "desktop lyrics show 桌面歌词 显示歌词".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: ctx.lyrics_visible.then(|| {
                    pick_locale(
                        locale,
                        "桌面歌词已显示",
                        "Desktop lyrics are already visible",
                    )
                    .to_string()
                }),
                target: CommandPaletteTarget::ShowDesktopLyrics,
            },
            CommandPaletteAction {
                id: "hide-lyrics".to_string(),
                title: pick_locale(locale, "隐藏桌面歌词", "Hide desktop lyrics").to_string(),
                description: pick_locale(
                    locale,
                    "关闭桌面歌词悬浮窗口",
                    "Close floating desktop lyrics window",
                )
                .to_string(),
                terms: "hide desktop lyrics 隐藏 桌面歌词 关闭歌词".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (!ctx.lyrics_visible).then(|| {
                    pick_locale(locale, "桌面歌词未开启", "Desktop lyrics are not enabled")
                        .to_string()
                }),
                target: CommandPaletteTarget::HideDesktopLyrics,
            },
            CommandPaletteAction {
                id: "equalizer".to_string(),
                title: pick_locale(locale, "打开均衡器", "Open Equalizer").to_string(),
                description: pick_locale(
                    locale,
                    "10 段参量均衡器与耳机频响补偿",
                    "10-band parametric EQ and headphone compensation",
                )
                .to_string(),
                terms: "eq equalizer parametric 均衡器 音效".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenEqualizer,
            },
            CommandPaletteAction {
                id: "dsp".to_string(),
                title: pick_locale(locale, "打开 DSP 工作台", "Open DSP Workbench").to_string(),
                description: pick_locale(
                    locale,
                    "音频效果链、AutoMix、VST3 宿主与防破音保护",
                    "Audio effects chain, AutoMix, VST3 host, and clip protection",
                )
                .to_string(),
                terms: "DSP 工作台 workbench DSP Rack 机架 音效".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenDspRack,
            },
            CommandPaletteAction {
                id: "device-profiles".to_string(),
                title: pick_locale(
                    locale,
                    "音频输出与设备预设",
                    "Audio output & device profiles",
                )
                .to_string(),
                description: pick_locale(
                    locale,
                    "切换声卡、独占模式与独立设备 DSP 配置",
                    "Switch audio device, exclusive mode, and per-device DSP",
                )
                .to_string(),
                terms: "device profiles audio output 设备 预设 声卡 独占".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenSettings {
                    section: SettingsSection::Playback,
                    anchor: Some("device-profiles".to_string()),
                },
            },
            CommandPaletteAction {
                id: "settings".to_string(),
                title: pick_locale(locale, "进入设置", "Open Settings").to_string(),
                description: pick_locale(
                    locale,
                    "应用偏好、音频输出与音乐库管理",
                    "App preferences, audio output, and library management",
                )
                .to_string(),
                terms: "settings preferences 设置 偏好 配置".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenSettings {
                    section: SettingsSection::Overview,
                    anchor: None,
                },
            },
            CommandPaletteAction {
                id: "appearance".to_string(),
                title: pick_locale(locale, "打开外观工作区", "Open Appearance Workspace")
                    .to_string(),
                description: pick_locale(
                    locale,
                    "背景壁纸、液态玻璃、强调色与界面排版",
                    "Backgrounds, liquid glass, accent colors, and layout",
                )
                .to_string(),
                terms: "appearance wallpaper liquid glass 外观 背景 玻璃".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenAppearance,
            },
            CommandPaletteAction {
                id: "theme-studio".to_string(),
                title: pick_locale(locale, "打开主题工坊", "Open Theme Studio").to_string(),
                description: pick_locale(
                    locale,
                    "预设皮肤、TEP 主题导入导出与高级 Token",
                    "Preset skins, TEP theme import/export, and advanced tokens",
                )
                .to_string(),
                terms: "theme studio preset 主题 工坊 皮肤".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenThemeStudio,
            },
            CommandPaletteAction {
                id: "plugins".to_string(),
                title: pick_locale(locale, "管理插件", "Manage Extensions").to_string(),
                description: pick_locale(
                    locale,
                    "查看、启用或安装音源及扩展插件",
                    "View, enable, or install audio sources and extensions",
                )
                .to_string(),
                terms: "plugins extensions 插件 扩展 音源".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenPlugins,
            },
            CommandPaletteAction {
                id: "login".to_string(),
                title: pick_locale(locale, "账号与在线服务登录", "Accounts & Online Services")
                    .to_string(),
                description: pick_locale(
                    locale,
                    "管理流媒体音源账号与登录状态",
                    "Manage streaming source accounts and login status",
                )
                .to_string(),
                terms: "login account profile 账号 登录 网易云".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenLogin,
            },
            CommandPaletteAction {
                id: "afterglow".to_string(),
                title: pick_locale(locale, "进入余晖模式", "Enter Afterglow Mode").to_string(),
                description: pick_locale(
                    locale,
                    "挂起完整渲染界面，以超低内存占用继续后台播放",
                    "Suspend full UI rendering for ultra-low-memory background playback",
                )
                .to_string(),
                terms: "afterglow low memory 余晖模式 后台 低占用".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::EnterAfterglow,
            },
            CommandPaletteAction {
                id: "mini-player".to_string(),
                title: pick_locale(locale, "打开迷你播放器", "Open Mini Player").to_string(),
                description: pick_locale(
                    locale,
                    "切换悬浮迷你播放器小窗",
                    "Toggle floating mini player window",
                )
                .to_string(),
                terms: "mini player compact window 迷你播放器 小窗".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenMiniPlayer,
            },
            CommandPaletteAction {
                id: "toggle-tone".to_string(),
                title: pick_locale(locale, "切换明暗色调", "Toggle Light / Dark Mode").to_string(),
                description: pick_locale(
                    locale,
                    "在浅色 / 深色主题模式间快速切换",
                    "Quickly switch between light and dark theme modes",
                )
                .to_string(),
                terms: "theme tone light dark 切换 浅色 深色 暗色 明暗".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::ToggleThemeTone,
            },
            CommandPaletteAction {
                id: "shortcut-cheat-sheet".to_string(),
                title: pick_locale(locale, "快捷键速查", "Keyboard Shortcuts").to_string(),
                description: pick_locale(
                    locale,
                    "查看所有应用内快捷键与全局组合键",
                    "View all in-app and global keyboard shortcuts",
                )
                .to_string(),
                terms: "shortcut cheat sheet keybindings 快捷键 速查 组合键".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenShortcutCheatSheet,
            },
            CommandPaletteAction {
                id: "queue-sessions".to_string(),
                title: pick_locale(locale, "队列会话管理", "Queue Sessions").to_string(),
                description: pick_locale(
                    locale,
                    "恢复或管理已保存的播放队列快照",
                    "Restore or manage saved playback queue snapshots",
                )
                .to_string(),
                terms: "queue sessions snapshots 队列 会话 快照".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenQueueSessions,
            },
            CommandPaletteAction {
                id: "playback-order".to_string(),
                title: pick_locale(
                    locale,
                    "切换播放模式 / 播放历史",
                    "Cycle Playback Order / History",
                )
                .to_string(),
                description: pick_locale(
                    locale,
                    "在顺序、单曲循环、列表循环与随机播放之间切换",
                    "Cycle between sequential, repeat one, repeat all, and shuffle",
                )
                .to_string(),
                terms: "playback order mode shuffle repeat 播放模式 顺序 随机 循环".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: None,
                target: CommandPaletteTarget::CyclePlaybackOrder,
            },
            CommandPaletteAction {
                id: "save-queue-session".to_string(),
                title: pick_locale(locale, "保存当前队列快照", "Save Current Queue Snapshot")
                    .to_string(),
                description: pick_locale(
                    locale,
                    "将当前待播队列保存为命名会话",
                    "Save the current playback queue as a named session",
                )
                .to_string(),
                terms: "save queue session 保存 队列 会话".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (ctx.queue_len == 0)
                    .then(|| pick_locale(locale, "当前队列为空", "Queue is empty").to_string()),
                target: CommandPaletteTarget::SaveQueueSession,
            },
            CommandPaletteAction {
                id: "undo-queue".to_string(),
                title: match locale {
                    AppLocale::ZhCn => ctx
                        .undo_label
                        .as_ref()
                        .map(|l| format!("撤销队列操作 ({l})"))
                        .unwrap_or_else(|| "撤销上次队列操作".to_string()),
                    AppLocale::EnUs => ctx
                        .undo_label
                        .as_ref()
                        .map(|l| format!("Undo queue action ({l})"))
                        .unwrap_or_else(|| "Undo last queue action".to_string()),
                },
                description: pick_locale(
                    locale,
                    "恢复到上一次队列变更前的状态",
                    "Restore the queue state before the last change",
                )
                .to_string(),
                terms: "undo queue 撤销 队列".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (!ctx.can_undo_queue).then(|| {
                    pick_locale(locale, "没有可撤销的队列操作", "No undoable queue action")
                        .to_string()
                }),
                target: CommandPaletteTarget::UndoQueue,
            },
            CommandPaletteAction {
                id: "clear-queue".to_string(),
                title: pick_locale(locale, "清空播放队列", "Clear Playback Queue").to_string(),
                description: pick_locale(
                    locale,
                    "移除待播列表中的全部曲目",
                    "Remove all tracks from the upcoming queue",
                )
                .to_string(),
                terms: "clear queue 清空 队列".to_string(),
                group: CommandPaletteGroup::Operation,
                disabled_reason: (ctx.queue_len == 0)
                    .then(|| pick_locale(locale, "当前队列为空", "Queue is empty").to_string()),
                target: CommandPaletteTarget::ClearQueue,
            },
        ];

        for page in pages {
            let desc = page
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| page.description.clone());
            actions.push(CommandPaletteAction {
                id: format!("page:{}", page.id),
                title: match locale {
                    AppLocale::ZhCn => format!("打开{}", page.title),
                    AppLocale::EnUs => format!("Open {}", page.title),
                },
                description: desc,
                terms: format!(
                    "{} {} page navigation 打开 页面",
                    page.title, page.description
                ),
                group: CommandPaletteGroup::Operation,
                disabled_reason: page.unavailable_reason.clone(),
                target: CommandPaletteTarget::OpenPage(page.target.clone()),
            });
        }

        for entry in builtin_settings_search_index_for(locale) {
            actions.push(CommandPaletteAction {
                id: format!("setting:{}", entry.id),
                title: entry.title,
                description: format!(
                    "{} · {:?}",
                    CommandPaletteGroup::Settings.label(locale),
                    entry.section
                ),
                terms: entry.terms,
                group: CommandPaletteGroup::Settings,
                disabled_reason: None,
                target: CommandPaletteTarget::OpenSettings {
                    section: entry.section,
                    anchor: Some(entry.id),
                },
            });
        }

        actions
    }
}

/// Filters `actions` against `query` supporting `>` command-only mode, whitespace multi-tokens,
/// and CJK Pinyin initials (`get_pinyin_initials`).
pub fn filter_command_palette_actions(
    actions: &[CommandPaletteAction],
    query: &str,
) -> Vec<CommandPaletteAction> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return actions
            .iter()
            .filter(|a| a.group == CommandPaletteGroup::Operation)
            .cloned()
            .collect();
    }

    let (commands_only, search_text) = if let Some(rest) = trimmed.strip_prefix('>') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };

    if search_text.is_empty() {
        return actions
            .iter()
            .filter(|a| !commands_only || a.group == CommandPaletteGroup::Operation)
            .cloned()
            .collect();
    }

    let tokens: Vec<String> = search_text
        .split_whitespace()
        .map(|tok| tok.to_ascii_lowercase())
        .filter(|tok| !tok.is_empty())
        .collect();

    actions
        .iter()
        .filter(|action| !commands_only || action.group == CommandPaletteGroup::Operation)
        .filter(|action| {
            let raw_haystack = format!("{} {} {}", action.title, action.description, action.terms);
            let lower = raw_haystack.to_lowercase();
            let norm = normalize_search_text(&raw_haystack);
            let initials = format!(
                "{} {} {}",
                get_pinyin_initials(&action.title),
                get_pinyin_initials(&action.description),
                get_pinyin_initials(&action.terms)
            )
            .to_ascii_lowercase();

            tokens.iter().all(|token| {
                let norm_tok = normalize_search_text(token);
                lower.contains(token.as_str())
                    || (!norm_tok.is_empty() && norm.contains(norm_tok.as_str()))
                    || initials.contains(token.as_str())
            })
        })
        .cloned()
        .collect()
}
