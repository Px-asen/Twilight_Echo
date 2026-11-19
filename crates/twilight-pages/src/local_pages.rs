//! Theme-adaptive Home variants, 100k virtualized SongList & detail views, Playlists, Recent, and Analytics.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, ObjectFit, PathBuilder, Pixels, Point, Render,
    SharedString, UniformListScrollHandle, Window, canvas, div, img, linear_color_stop,
    linear_gradient, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use twilight_core::{HomePageMode, RecentScope};
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{ThemeIconSlot, ThemeMode};
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, CoverImg, ExplicitBadge, HeroDeckVariant,
    SearchField, ThemeIcon, VirtualTable, compute_virtual_table_range, estimate_grid_columns,
    hero_deck_image_source, hsla_from_rgb_u8, ui_svg_icon, ui_svgs,
};

pub const SONG_LIST_ROW_HEIGHT_PX: f64 = 56.0;
pub const SONG_LIST_OVERSCAN_ROWS: usize = 8;

/// 5 theme-adaptive Home dashboards selected from `HomePageMode`, library count & preset (`LocalHome.vue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HomeVariant {
    #[default]
    LocalHome,
    OnlineHome,
    ArchiveHome,
    NightHarborHome,
    SoundFieldHome,
}

/// Resolves exact Home layout variant matching `LocalHome.vue`.
pub fn resolve_home_variant(
    home_page_mode: HomePageMode,
    total_local_tracks: usize,
    preset_id: BuiltInThemePresetId,
) -> HomeVariant {
    let show_online = matches!(home_page_mode, HomePageMode::Streaming)
        || (matches!(home_page_mode, HomePageMode::Auto) && total_local_tracks == 0);
    if show_online {
        return HomeVariant::OnlineHome;
    }
    match preset_id {
        BuiltInThemePresetId::AuroraReference => HomeVariant::ArchiveHome,
        BuiltInThemePresetId::ObsidianGlass => HomeVariant::NightHarborHome,
        BuiltInThemePresetId::PaperLight => HomeVariant::SoundFieldHome,
        _ => HomeVariant::LocalHome,
    }
}

/// Display view style inside `SongListView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SongListDisplayMode {
    #[default]
    Table,
    AlbumGrid,
    ArtistGrid,
    FolderGrid,
}

/// Sub-panel / inspector mode hosted alongside `SongListView` & detail views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LibraryDetailSection {
    #[default]
    Tracks,
    AlbumDetail,
    ArtistDetail,
    ArtistIdentity,
    GenreBrowse,
    GenreWorkspace,
    MusicFocus,
    MusicExploration,
    MusicTags,
    PersonalRatings,
    PersonalPreferences,
    MusicVersions,
}

/// Lightweight track row DTO supporting 100k+ virtualized tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryTrackItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: f64,
    pub cover_url: Option<String>,
    pub explicit: bool,
    pub rating: u8,
    pub format_badge: String,
    pub version_label: Option<String>,
}

/// Album summary DTO for Grid view & `AlbumDetailHeader`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumSummaryItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub release_date: Option<String>,
    pub track_count: usize,
    pub cover_url: Option<String>,
    pub genre: Option<String>,
    pub rating: u8,
}

/// Artist detail & identity summary DTO (`ArtistDetailPage` / `ArtistIdentityPage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistProfileModel {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub bio: String,
    pub cover_url: Option<String>,
    pub album_count: usize,
    pub track_count: usize,
}

/// Genre item rendered inside `GenreBrowse` / `GenreWorkspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenreSummaryItem {
    pub name: String,
    pub track_count: usize,
    pub album_count: usize,
}

/// Focus rule node inside `MusicFocusPanel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusRuleItem {
    pub field: String,
    pub operator: String,
    pub value: String,
}

/// Playlist summary DTO for `ApplicationPlaylistsPage` (`PlaylistLibrary` + `AggregatePlaylist`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistCardItem {
    pub id: String,
    pub title: String,
    pub track_count: usize,
    pub is_aggregate: bool,
    pub rule_summary: Option<String>,
    pub cover_url: Option<String>,
}

/// Listening analytics summary metrics for `ListeningAnalyticsPage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ListeningAnalyticsModel {
    pub total_plays: u64,
    pub total_minutes: u64,
    pub distinct_tracks: usize,
    pub streak_days: u32,
    pub range_label: String,
    pub top_artists: Vec<(String, u64)>,
    pub top_tracks: Vec<(String, u64)>,
    pub daily_activity_minutes: Vec<(String, u64)>,
}

/// Contiguous half-open `[start, end)` range inside a library multi-selection lease.
pub type SelectionRange = (usize, usize);

/// Pure selection lease manager matching `librarySelectionLease.ts` & multi-select `SongList` keyboard interactions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionLeaseManager {
    pub lease_id: u64,
    pub content_revision: u64,
    pub history_revision: u64,
    pub total_items: usize,
    pub selected_ranges: Vec<SelectionRange>,
    pub anchor_index: Option<usize>,
    pub cursor_index: Option<usize>,
}

impl SelectionLeaseManager {
    pub fn new(total_items: usize, content_revision: u64, history_revision: u64) -> Self {
        Self {
            lease_id: 1,
            content_revision,
            history_revision,
            total_items,
            selected_ranges: Vec::new(),
            anchor_index: None,
            cursor_index: None,
        }
    }

    /// Invalidates active lease ranges cleanly when library content revision advances.
    pub fn sync_revision(
        &mut self,
        total_items: usize,
        content_revision: u64,
        history_revision: u64,
    ) {
        if self.content_revision != content_revision || self.total_items != total_items {
            self.lease_id += 1;
            self.content_revision = content_revision;
            self.history_revision = history_revision;
            self.total_items = total_items;
            self.selected_ranges.clear();
            self.anchor_index = None;
            self.cursor_index = None;
        }
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.selected_ranges
            .iter()
            .any(|&(s, e)| index >= s && index < e)
    }

    pub fn selected_count(&self) -> usize {
        self.selected_ranges.iter().map(|&(s, e)| e - s).sum()
    }

    pub fn clear(&mut self) {
        self.selected_ranges.clear();
        self.anchor_index = None;
    }

    pub fn select_single(&mut self, index: usize) {
        if index >= self.total_items {
            return;
        }
        self.selected_ranges = vec![(index, index + 1)];
        self.anchor_index = Some(index);
        self.cursor_index = Some(index);
        self.lease_id += 1;
    }

    pub fn toggle_index(&mut self, index: usize) {
        if index >= self.total_items {
            return;
        }
        if self.is_selected(index) {
            let mut next = Vec::new();
            for &(s, e) in &self.selected_ranges {
                if index < s || index >= e {
                    next.push((s, e));
                } else {
                    if index > s {
                        next.push((s, index));
                    }
                    if index + 1 < e {
                        next.push((index + 1, e));
                    }
                }
            }
            self.selected_ranges = next;
        } else {
            self.selected_ranges.push((index, index + 1));
            self.merge_ranges();
        }
        self.anchor_index = Some(index);
        self.cursor_index = Some(index);
        self.lease_id += 1;
    }

    pub fn select_range_to(&mut self, index: usize) {
        if index >= self.total_items {
            return;
        }
        let anchor = self
            .anchor_index
            .unwrap_or(index)
            .min(self.total_items.saturating_sub(1));
        let lo = anchor.min(index);
        let hi = anchor.max(index) + 1;
        self.selected_ranges = vec![(lo, hi)];
        self.cursor_index = Some(index);
        self.lease_id += 1;
    }

    pub fn select_all(&mut self) {
        if self.total_items == 0 {
            return;
        }
        self.selected_ranges = vec![(0, self.total_items)];
        self.anchor_index = Some(0);
        self.cursor_index = Some(self.total_items - 1);
        self.lease_id += 1;
    }

    /// Keyboard arrow navigation (`ArrowUp` / `ArrowDown` with optional `Shift` extension).
    pub fn step_cursor(&mut self, delta: isize, extend_selection: bool) -> Option<usize> {
        if self.total_items == 0 {
            return None;
        }
        let cur = self.cursor_index.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, self.total_items as isize - 1) as usize;
        if extend_selection {
            self.select_range_to(next);
        } else {
            self.select_single(next);
        }
        Some(next)
    }

    fn merge_ranges(&mut self) {
        if self.selected_ranges.len() <= 1 {
            return;
        }
        self.selected_ranges.sort_unstable();
        let mut merged: Vec<SelectionRange> = Vec::with_capacity(self.selected_ranges.len());
        for (s, e) in self.selected_ranges.drain(..) {
            if let Some(last) = merged.last_mut() {
                if s <= last.1 {
                    last.1 = last.1.max(e);
                    continue;
                }
            }
            merged.push((s, e));
        }
        self.selected_ranges = merged;
    }
}

/// Active local-library page route inside `LocalPagesView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LocalPageRoute {
    #[default]
    Home,
    SongList,
    Playlists,
    RecentPlayback,
    ListeningAnalytics,
}

/// Unified decoupled state model driving Home, SongList, Playlists, Recent, and Analytics pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalPagesViewModel {
    pub theme_mode: ThemeMode,
    pub preset_id: BuiltInThemePresetId,
    pub home_page_mode: HomePageMode,
    pub route: LocalPageRoute,
    pub viewport_width_px: f32,
    pub total_library_tracks: usize,
    pub content_revision: u64,
    pub history_revision: u64,
    pub search_query: String,
    pub song_display_mode: SongListDisplayMode,
    pub detail_section: LibraryDetailSection,
    pub recent_scope: RecentScope,
    pub active_genre: Option<String>,
    pub selected_album: Option<AlbumSummaryItem>,
    pub selected_artist: Option<ArtistProfileModel>,
    pub tracks: Vec<LibraryTrackItem>,
    pub albums: Vec<AlbumSummaryItem>,
    pub artists: Vec<ArtistProfileModel>,
    pub genres: Vec<GenreSummaryItem>,
    pub focus_rules: Vec<FocusRuleItem>,
    pub tags: Vec<(String, usize)>,
    pub ratings_filter: Option<u8>,
    pub exploration_shelves: Vec<(String, Vec<AlbumSummaryItem>)>,
    pub playlists: Vec<PlaylistCardItem>,
    pub recent_tracks: Vec<LibraryTrackItem>,
    pub analytics: ListeningAnalyticsModel,
    #[serde(default)]
    pub active_track_id: Option<String>,
    #[serde(default)]
    pub online_search_enabled: bool,
    #[serde(default)]
    pub sort_label: String,
}

impl Default for LocalPagesViewModel {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            preset_id: BuiltInThemePresetId::TwilightEchoDefault,
            home_page_mode: HomePageMode::Auto,
            route: LocalPageRoute::Home,
            viewport_width_px: 1200.0,
            total_library_tracks: 0,
            content_revision: 1,
            history_revision: 1,
            search_query: String::new(),
            song_display_mode: SongListDisplayMode::Table,
            detail_section: LibraryDetailSection::Tracks,
            recent_scope: RecentScope::Device,
            active_genre: None,
            selected_album: None,
            selected_artist: None,
            tracks: Vec::new(),
            albums: Vec::new(),
            artists: Vec::new(),
            genres: Vec::new(),
            focus_rules: Vec::new(),
            tags: Vec::new(),
            ratings_filter: None,
            exploration_shelves: Vec::new(),
            playlists: Vec::new(),
            recent_tracks: Vec::new(),
            analytics: ListeningAnalyticsModel::default(),
            active_track_id: None,
            online_search_enabled: false,
            sort_label: "名称 A-Z".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LocalPagesAction {
    NavigateRoute(LocalPageRoute),
    SetSearchQuery(String),
    ToggleOnlineSearch,
    CycleSortOrder,
    RefreshLibrary,
    SetDisplayMode(SongListDisplayMode),
    SetDetailSection(LibraryDetailSection),
    SetRecentScope(RecentScope),
    PlayAllTracks,
    ShuffleAllTracks,
    PlayTrack(String),
    OpenAlbum(String),
    OpenArtist(String),
    SelectGenre(String),
    OpenPlaylist(String),
    CreatePlaylist { aggregate: bool },
    RateTrack { track_id: String, stars: u8 },
    ApplyFocusRules(Vec<FocusRuleItem>),
    OpenImportSettings,
    OpenAnalyticsClear,
    BatchPlaySelected(Vec<SelectionRange>),
}

#[derive(Clone, Default)]
pub struct LocalPagesActions {
    pub on_action: Option<Arc<dyn Fn(&LocalPagesAction) + Send + Sync>>,
}

impl std::fmt::Debug for LocalPagesActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalPagesActions")
            .field("has_handler", &self.on_action.is_some())
            .finish()
    }
}

impl LocalPagesActions {
    pub fn with_handler(handler: impl Fn(&LocalPagesAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(handler)),
        }
    }

    pub fn dispatch(&self, action: &LocalPagesAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }
}

fn format_mm_ss(sec: f64) -> String {
    if !sec.is_finite() || sec <= 0.0 {
        return "0:00".to_string();
    }
    let total = sec.floor() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn circle_points(cx: f32, cy: f32, r: f32, segments: usize) -> Vec<Point<Pixels>> {
    (0..segments)
        .map(|i| {
            let a = (i as f32 / segments as f32) * std::f32::consts::TAU;
            point(px(cx + r * a.cos()), px(cy + r * a.sin()))
        })
        .collect()
}

fn cover_accent_from_title(title: &str) -> u32 {
    if title.contains('夜') || title.to_lowercase().contains("nocturne") {
        return 0x2563eb;
    }
    let hash = title
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    const PALETTE: [u32; 6] = [0x2563eb, 0x0d9488, 0x7c3aed, 0xdb2777, 0xd97706, 0x0284c7];
    PALETTE[(hash as usize) % PALETTE.len()]
}

/// Renders the signature Twilight Echo `-6deg` tilted album sleeve + grooved vinyl record,
/// matching Electron's `LocalHome.vue` / `NightHarborHome.vue` (`01,02,03,23,25,26,27`).
fn render_hero_vinyl_deck(title: &str, variant: HeroDeckVariant, size_scale: f32) -> AnyElement {
    let box_w = 344.0 * size_scale;
    let box_h = 264.0 * size_scale;
    let initial = title
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "♪".to_string());
    let is_obsidian = matches!(variant, HeroDeckVariant::ObsidianDarkVinyl { .. });

    div()
        .relative()
        .w(px(box_w))
        .h(px(box_h))
        .flex_shrink_0()
        .child(
            img(hero_deck_image_source(variant))
                .w(px(box_w))
                .h(px(box_h))
                .object_fit(ObjectFit::Contain),
        )
        .when(is_obsidian, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(34.0 * size_scale))
                    .top(px(40.0 * size_scale))
                    .w(px(184.0 * size_scale))
                    .h(px(184.0 * size_scale))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .py(px(14.0 * size_scale))
                    .child(div())
                    .child(
                        div()
                            .font_family("Georgia")
                            .text_size(px(62.0 * size_scale))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xffffffe8))
                            .child(initial),
                    )
                    .child(
                        div()
                            .text_size(px(9.0 * size_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0xffffff90))
                            .child("TWILIGHT RECORDS"),
                    ),
            )
        })
        .into_any_element()
}

/// Interactive GPUI renderer for Home, SongList (100k VirtualTable/VirtualGrid + SelectionLease), Playlists, Recent, and Analytics.
pub struct LocalPagesView {
    pub model: LocalPagesViewModel,
    pub actions: LocalPagesActions,
    pub selection: SelectionLeaseManager,
    pub table_scroll: UniformListScrollHandle,
    pub grid_scroll: UniformListScrollHandle,
}

impl LocalPagesView {
    pub fn new(model: LocalPagesViewModel, actions: LocalPagesActions) -> Self {
        let selection = SelectionLeaseManager::new(
            model.tracks.len(),
            model.content_revision,
            model.history_revision,
        );
        Self {
            model,
            actions,
            selection,
            table_scroll: UniformListScrollHandle::new(),
            grid_scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn update_model(&mut self, model: LocalPagesViewModel) {
        self.selection.sync_revision(
            model.tracks.len(),
            model.content_revision,
            model.history_revision,
        );
        self.model = model;
    }

    fn render_home(&self, dark: bool) -> AnyElement {
        let variant = resolve_home_variant(
            self.model.home_page_mode,
            self.model.total_library_tracks,
            self.model.preset_id,
        );
        let m = &self.model;
        let is_neon = m.preset_id == BuiltInThemePresetId::NeonGradient;
        let is_zen = m.preset_id == BuiltInThemePresetId::ZenMinimal;
        let muted = if dark { rgb(0x8e95a5) } else { rgb(0x64748b) };
        let border_subtle = if is_neon {
            rgba(0xff3fa432)
        } else if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a12)
        };
        let card_surface = if is_neon {
            rgba(0x140824cc)
        } else if is_zen && !dark {
            rgba(0xfbfaf6f5)
        } else if dark {
            rgba(0xffffff08)
        } else {
            rgba(0xffffffef)
        };
        let hero_bg = if is_neon {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(20, 12, 38, 0.90), 0.0),
                linear_color_stop(hsla_from_rgb_u8(26, 22, 68, 0.88), 1.0),
            )
        } else if is_zen && !dark {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(242, 243, 245, 0.96), 0.0),
                linear_color_stop(hsla_from_rgb_u8(229, 232, 240, 0.96), 1.0),
            )
        } else if dark {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(22, 24, 30, 0.96), 0.0),
                linear_color_stop(hsla_from_rgb_u8(24, 38, 68, 0.94), 1.0),
            )
        } else {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(252, 253, 255, 0.98), 0.0),
                linear_color_stop(hsla_from_rgb_u8(194, 212, 252, 0.92), 1.0),
            )
        };

        let hero_track = m
            .active_track_id
            .as_deref()
            .and_then(|aid| m.tracks.iter().find(|t| t.id == aid))
            .or_else(|| m.recent_tracks.first())
            .or_else(|| m.tracks.first());
        let act_shuffle = self.actions.clone();
        let act_play = self.actions.clone();
        let act_songs = self.actions.clone();
        let act_albums = self.actions.clone();
        let act_artists = self.actions.clone();
        let act_import = self.actions.clone();

        let track_count = m.total_library_tracks.max(m.tracks.len());
        let album_count = m.albums.len();
        let artist_count = m.artists.len();
        let total_minutes = m
            .analytics
            .total_minutes
            .max(if track_count > 0 { 46 } else { 0 });

        let page_content: AnyElement = match variant {
            HomeVariant::LocalHome => {
                // Header: date + 本地音乐库 caption + bold 夜深了 (matching `ref_screenshots/01,02,03,25,26,27`)
                let header = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child("11月19日 · 周四 · 本地音乐库"),
                    )
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .child("夜深了"),
                    );

                // Hero card (`上次播放`, solid `[▶ 播放]` + bordered `[⇄ 随机播放]`, grooved vinyl peeking behind cover)
                let hero: AnyElement = if let Some(track) = hero_track {
                    let play_tid = track.id.clone();
                    let fmt_pill = if track.format_badge.trim().is_empty() {
                        "FLAC · 96kHz".to_string()
                    } else {
                        track.format_badge.clone()
                    };
                    let primary_btn_bg = if dark { rgb(0xffffff) } else { rgb(0x0f172a) };
                    let primary_btn_fg = if dark { rgb(0x0b0e14) } else { rgb(0xffffff) };

                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(28.0))
                        .px(px(36.0))
                        .py(px(34.0))
                        .rounded(px(24.0))
                        .bg(hero_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child("上次播放"),
                                )
                                .child(
                                    div()
                                        .text_size(px(34.0))
                                        .font_weight(FontWeight::BOLD)
                                        .line_height(px(40.0))
                                        .text_ellipsis()
                                        .child(track.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if dark {
                                            rgb(0xd4d8e2)
                                        } else {
                                            rgb(0x334155)
                                        })
                                        .child(track.artist.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(muted)
                                                .child(track.album.clone()),
                                        )
                                        .child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded(px(6.0))
                                                .border_1()
                                                .border_color(border_subtle)
                                                .bg(if dark {
                                                    rgba(0xffffff08)
                                                } else {
                                                    rgba(0x0f172a06)
                                                })
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .child(fmt_pill),
                                        ),
                                )
                                .child(
                                    div()
                                        .mt(px(14.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .id("home-hero-play")
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(7.0))
                                                .h(px(42.0))
                                                .px(px(22.0))
                                                .rounded_full()
                                                .bg(primary_btn_bg)
                                                .text_color(primary_btn_fg)
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_ev, _w, _cx| {
                                                        act_play.dispatch(
                                                            &LocalPagesAction::PlayTrack(
                                                                play_tid.clone(),
                                                            ),
                                                        );
                                                    },
                                                )
                                                .child(
                                                    ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                        .size(px(13.0))
                                                        .color(primary_btn_fg),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.5))
                                                        .font_weight(FontWeight::BOLD)
                                                        .child("播放"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("home-hero-shuffle")
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(7.0))
                                                .h(px(42.0))
                                                .px(px(20.0))
                                                .rounded_full()
                                                .bg(if dark {
                                                    rgba(0xffffff0a)
                                                } else {
                                                    rgba(0xffffffb8)
                                                })
                                                .border_1()
                                                .border_color(border_subtle)
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_ev, _w, _cx| {
                                                        act_shuffle.dispatch(
                                                            &LocalPagesAction::ShuffleAllTracks,
                                                        );
                                                    },
                                                )
                                                .child(
                                                    ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                        .size(px(14.0)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child("随机播放"),
                                                ),
                                        ),
                                ),
                        )
                        .child(render_hero_vinyl_deck(
                            &track.title,
                            HeroDeckVariant::TrackCover {
                                accent_rgb: cover_accent_from_title(&track.title),
                                dark,
                            },
                            0.90,
                        ))
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(14.0))
                        .p(px(40.0))
                        .rounded(px(24.0))
                        .bg(hero_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::BOLD)
                                .child("暂无本地音乐"),
                        )
                        .child(
                            BohrButton::new("home-empty-import", "添加音乐库文件夹")
                                .size(BohrButtonSize::Lg)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_ev, _w, _cx| {
                                    act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                                }),
                        )
                        .into_any_element()
                };

                // 3 horizontal stat cards matching `ref_screenshots/01_home_dark.png`
                let stat_card = |id: &'static str,
                                 slot: ThemeIconSlot,
                                 value: String,
                                 sub: String,
                                 act_nav: LocalPagesActions,
                                 mode: SongListDisplayMode| {
                    div()
                        .id(id)
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(22.0))
                        .py(px(18.0))
                        .rounded(px(18.0))
                        .bg(card_surface)
                        .border_1()
                        .border_color(border_subtle)
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgba(0x3b82f655)))
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_nav.dispatch(&LocalPagesAction::NavigateRoute(
                                LocalPageRoute::SongList,
                            ));
                            act_nav.dispatch(&LocalPagesAction::SetDisplayMode(mode));
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(ThemeIcon::new(slot).size(px(20.0)).color(rgb(0x3b82f6)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(22.0))
                                                .font_weight(FontWeight::BOLD)
                                                .child(value),
                                        )
                                        .child(
                                            div().text_size(px(12.0)).text_color(muted).child(sub),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(12.0)).text_color(muted).child("↗"))
                };

                let figures = div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .child(stat_card(
                        "fig-tracks",
                        ThemeIconSlot::NavigationSongs,
                        track_count.to_string(),
                        format!("首歌曲 · 共 {total_minutes} 分钟"),
                        act_songs.clone(),
                        SongListDisplayMode::Table,
                    ))
                    .child(stat_card(
                        "fig-albums",
                        ThemeIconSlot::NavigationAlbums,
                        album_count.to_string(),
                        "张专辑".into(),
                        act_albums,
                        SongListDisplayMode::AlbumGrid,
                    ))
                    .child(stat_card(
                        "fig-artists",
                        ThemeIconSlot::NavigationArtists,
                        artist_count.to_string(),
                        "位艺术家".into(),
                        act_artists,
                        SongListDisplayMode::ArtistGrid,
                    ));

                // `最近添加` 6-card shelf with top-left white format pill badges
                let act_all_songs = self.actions.clone();
                let mut recent_row = div().grid().grid_cols(6).gap(px(16.0)).w_full();
                for (ti, tr) in m.tracks.iter().take(6).enumerate() {
                    let tid = tr.id.clone();
                    let act_tr = self.actions.clone();
                    let short_fmt = tr
                        .format_badge
                        .split('·')
                        .next()
                        .unwrap_or("FLAC")
                        .trim()
                        .to_string();
                    recent_row = recent_row.child(
                        div()
                            .id(SharedString::from(format!("home-recent-{ti}-{}", tr.id)))
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_tr.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                            })
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(180.0))
                                    .rounded(px(14.0))
                                    .overflow_hidden()
                                    .child(CoverImg::new(tr.cover_url.clone(), px(184.0), px(14.0)))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(10.0))
                                            .left(px(10.0))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded_full()
                                            .bg(rgb(0xffffff))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0x0f172a))
                                            .child(short_fmt),
                                    ),
                            ),
                    );
                }

                let recent_section = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(19.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child("最近添加"),
                            )
                            .child(
                                div()
                                    .id("home-all-songs-pill")
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .rounded_full()
                                    .bg(card_surface)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_all_songs.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                    })
                                    .child("全部歌曲 →"),
                            ),
                    )
                    .child(recent_row);

                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .max_w(px(if is_zen { 860.0 } else { 1190.0 }))
                    .w_full()
                    .mx_auto()
                    .child(header)
                    .child(hero)
                    .child(figures)
                    .child(recent_section)
                    .into_any_element()
            }
            HomeVariant::OnlineHome => {
                // Exact Electron empty / online home (`00_empty_home.png`)
                let act_import2 = act_import.clone();
                let act_import3 = act_import.clone();
                let act_import4 = act_import.clone();
                let online_card_bg = if dark {
                    rgba(0xffffff08)
                } else {
                    rgba(0xffffffeb)
                };
                let online_pill_bg = if dark { rgb(0xffffff) } else { rgb(0x0f172a) };
                let online_pill_fg = if dark { rgb(0x0b0e14) } else { rgb(0xffffff) };
                let empty_deck = div()
                    .relative()
                    .w(px(336.0))
                    .h(px(252.0))
                    .flex_shrink_0()
                    .child(
                        img(hero_deck_image_source(HeroDeckVariant::EmptyOnlineSleeve {
                            dark,
                        }))
                        .w(px(336.0))
                        .h(px(252.0))
                        .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(36.0))
                            .top(px(58.0))
                            .child(ui_svg_icon(ui_svgs::HEADPHONES, px(26.0), rgb(0xf8fafc))),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(38.0))
                            .top(px(152.0))
                            .flex()
                            .flex_col()
                            .line_height(px(17.0))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xf8fafc))
                            .child("TWILIGHT")
                            .child("ECHO"),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(74.0))
                            .bottom(px(8.0))
                            .text_size(px(8.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0x94a3b8b8))
                            .child("TWILIGHT ECHO  /  PRESS PLAY"),
                    );

                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.0))
                    .max_w(px(1040.0))
                    .w_full()
                    .mx_auto()
                    .pt(px(26.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child("下午好"),
                            )
                            .child(
                                div()
                                    .id("online-import-btn")
                                    .px(px(15.0))
                                    .py(px(8.0))
                                    .rounded_full()
                                    .bg(online_card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                                    })
                                    .child(ui_svg_icon(ui_svgs::FOLDER_PLUS, px(14.0), muted))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("添加本地音乐"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(28.0))
                            .px(px(44.0))
                            .py(px(32.0))
                            .rounded(px(24.0))
                            .bg(hero_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(22.0))
                                    .child(
                                        div()
                                            .text_size(px(38.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("在线音乐"),
                                    )
                                    .child(
                                        div()
                                            .id("online-connect-pill")
                                            .w(px(176.0))
                                            .h(px(44.0))
                                            .rounded_full()
                                            .bg(online_pill_bg)
                                            .text_color(online_pill_fg)
                                            .cursor_pointer()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(8.0))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_import2.dispatch(
                                                    &LocalPagesAction::OpenImportSettings,
                                                );
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("接入在线音源"),
                                            )
                                            .child(div().text_size(px(14.0)).child("→")),
                                    ),
                            )
                            .child(empty_deck),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(16.0))
                            .w_full()
                            .child(
                                div()
                                    .id("online-card-radio")
                                    .flex_1()
                                    .px(px(22.0))
                                    .py(px(20.0))
                                    .rounded(px(16.0))
                                    .bg(online_card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_import3.dispatch(&LocalPagesAction::OpenImportSettings);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(14.0))
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h(px(36.0))
                                                    .rounded(px(10.0))
                                                    .bg(rgba(0x3b82f618))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(ui_svg_icon(
                                                        ui_svgs::MIC,
                                                        px(17.0),
                                                        rgb(0x60a5fa),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("电台与播客"),
                                            ),
                                    )
                                    .child(div().text_size(px(13.0)).text_color(muted).child("↗")),
                            )
                            .child(
                                div()
                                    .id("online-card-sources")
                                    .flex_1()
                                    .px(px(22.0))
                                    .py(px(20.0))
                                    .rounded(px(16.0))
                                    .bg(online_card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_import4.dispatch(&LocalPagesAction::OpenImportSettings);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(14.0))
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h(px(36.0))
                                                    .rounded(px(10.0))
                                                    .bg(rgba(0x3b82f618))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(ui_svg_icon(
                                                        ui_svgs::PLUS_CIRCLE,
                                                        px(17.0),
                                                        rgb(0x60a5fa),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("接入更多音源"),
                                            ),
                                    )
                                    .child(div().text_size(px(13.0)).text_color(muted).child("↗")),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(8.0))
                            .pt(px(14.0))
                            .border_t_1()
                            .border_color(border_subtle)
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child("管理音源  ↗"),
                            ),
                    )
                    .into_any_element()
            }
            HomeVariant::ArchiveHome => {
                // `22_preset_aurora.png`: `Hi, music lover.` + 4 stat cards + royal-blue `IN ROTATION / 最近活动` showcase
                let stat_tile = |icon_el: AnyElement,
                                 val: String,
                                 lbl: &'static str,
                                 extra: Option<&'static str>| {
                    div()
                        .flex_1()
                        .px(px(20.0))
                        .py(px(18.0))
                        .rounded(px(10.0))
                        .bg(if dark { rgb(0x20212b) } else { rgb(0xffffff) })
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(icon_el)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(24.0))
                                                .font_weight(FontWeight::BOLD)
                                                .child(val),
                                        )
                                        .child(
                                            div().text_size(px(11.5)).text_color(muted).child(lbl),
                                        ),
                                ),
                        )
                        .when_some(extra, |this, tag| {
                            this.child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(muted.opacity(0.6))
                                    .child(tag),
                            )
                        })
                };

                let mut rotation_cards = div().grid().grid_cols(5).gap(px(16.0)).w_full();
                for (ti, tr) in m.tracks.iter().take(5).enumerate() {
                    let tid = tr.id.clone();
                    let act_t = self.actions.clone();
                    let initial: String = tr
                        .title
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "M".into());
                    rotation_cards = rotation_cards.child(
                        div()
                            .id(SharedString::from(format!("arc-rot-{ti}-{}", tr.id)))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_t.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                            })
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(210.0))
                                    .rounded(px(6.0))
                                    .overflow_hidden()
                                    .bg(linear_gradient(
                                        145.0,
                                        linear_color_stop(rgb(0x6d8ef7), 0.0),
                                        linear_color_stop(rgb(0x3b66f5), 1.0),
                                    ))
                                    .p(px(16.0))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(24.0))
                                            .left(px(24.0))
                                            .right(px(24.0))
                                            .bottom(px(24.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgba(0x0b122424)),
                                    )
                                    .child(div())
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .justify_center()
                                            .font_family("Georgia")
                                            .text_size(px(64.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(0x0b1224))
                                            .child(initial),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgba(0x0b122488))
                                            .child("TWILIGHT RECORDS"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .text_ellipsis()
                                    .child(tr.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgba(0xffffffa8))
                                    .text_ellipsis()
                                    .child(tr.artist.clone()),
                            ),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .max_w(px(1280.0))
                    .w_full()
                    .mx_auto()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .size(px(5.0))
                                                    .rounded_full()
                                                    .bg(rgb(0x3b82f6)),
                                            )
                                            .child(
                                                div().text_size(px(10.5)).text_color(muted).child(
                                                    "YOUR PERSONAL MUSIC ROOM   |   11月19日星期四",
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .child(
                                                div()
                                                    .font_family("Georgia")
                                                    .text_size(px(46.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("Hi, music lover"),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Georgia")
                                                    .text_size(px(46.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(0x3b82f6))
                                                    .child("."),
                                            ),
                                    )
                                    .child(
                                        div().text_size(px(12.5)).text_color(muted).child("夜深了"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("arc-roam-btn")
                                    .px(px(18.0))
                                    .py(px(10.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(border_subtle)
                                    .bg(card_surface)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_shuffle.dispatch(&LocalPagesAction::ShuffleAllTracks);
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                            .size(px(14.0))
                                            .color(rgb(0x60a5fa)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("随心漫游  ↗"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(14.0))
                            .child(stat_tile(
                                ThemeIcon::new(ThemeIconSlot::NavigationArtists)
                                    .size(px(22.0))
                                    .color(muted)
                                    .into_any_element(),
                                artist_count.to_string(),
                                "位艺术家",
                                None,
                            ))
                            .child(stat_tile(
                                ThemeIcon::new(ThemeIconSlot::NavigationAlbums)
                                    .size(px(22.0))
                                    .color(muted)
                                    .into_any_element(),
                                album_count.to_string(),
                                "张专辑",
                                None,
                            ))
                            .child(stat_tile(
                                ThemeIcon::new(ThemeIconSlot::NavigationSongs)
                                    .size(px(22.0))
                                    .color(muted)
                                    .into_any_element(),
                                track_count.to_string(),
                                "首歌曲",
                                None,
                            ))
                            .child(stat_tile(
                                ui_svg_icon(ui_svgs::HOURGLASS, px(22.0), muted),
                                total_minutes.to_string(),
                                "分钟音乐",
                                Some("ALL YOURS"),
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(26.0))
                            .rounded(px(16.0))
                            .bg(rgb(0x1b3f8c))
                            .flex()
                            .flex_col()
                            .gap(px(18.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgba(0xffffffa0))
                                                    .child("IN ROTATION"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(16.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(20.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(rgb(0xffffff))
                                                            .child("最近活动 ·"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .text_color(rgba(0xffffff99))
                                                            .child("最近收听"),
                                                    )
                                                    .child(
                                                        div()
                                                            .pb(px(4.0))
                                                            .border_b_2()
                                                            .border_color(rgb(0xffffff))
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(rgb(0xffffff))
                                                            .child("最近添加"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(rgba(0xffffffc8))
                                                    .child("01 / 03"),
                                            )
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .h(px(28.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgba(0xffffff38))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(rgb(0xffffff))
                                                    .child("<"),
                                            )
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .h(px(28.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgba(0xffffff38))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(rgb(0xffffff))
                                                    .child(">"),
                                            ),
                                    ),
                            )
                            .child(rotation_cards),
                    )
                    .into_any_element()
            }
            HomeVariant::NightHarborHome => {
                // `23_preset_obsidian.png`: `夜深了` + deck card w/ black vinyl + right stats & `不如，随心一首。` + `01 最近轮换`
                let title_str = hero_track
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "夜曲 (Twilight Nocturne)".into());
                let artist_str = hero_track
                    .map(|t| t.artist.clone())
                    .unwrap_or_else(|| "周杰伦".into());
                let album_str = hero_track
                    .map(|t| t.album.clone())
                    .unwrap_or_else(|| "十一月的萧邦 · Hi-Res".into());
                let play_tid = hero_track.map(|t| t.id.clone()).unwrap_or_default();

                let mut rotation_grid = div().grid().grid_cols(2).gap(px(16.0)).w_full();
                for (ri, tr) in m.tracks.iter().take(4).enumerate() {
                    let tid = tr.id.clone();
                    let act_tr = self.actions.clone();
                    rotation_grid = rotation_grid.child(
                        div()
                            .id(SharedString::from(format!("nh-rot-{ri}-{}", tr.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(border_subtle)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_tr.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .w(px(22.0))
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(format!("{:02}", ri + 1)),
                                    )
                                    .child(CoverImg::new(tr.cover_url.clone(), px(42.0), px(8.0)))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_ellipsis()
                                                    .child(tr.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .text_ellipsis()
                                                    .child(tr.artist.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .child(format_mm_ss(tr.duration_sec)),
                                    )
                                    .child(
                                        div()
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(border_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                    .size(px(11.0)),
                                            ),
                                    ),
                            ),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.0))
                    .max_w(px(1300.0))
                    .w_full()
                    .mx_auto()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(36.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child("夜深了"),
                            )
                            .child(
                                div()
                                    .id("nh-lib-link")
                                    .text_size(px(12.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_songs.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                    })
                                    .child("我的音乐库  ↗"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(36.0))
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .p(px(26.0))
                                    .rounded(px(20.0))
                                    .bg(rgb(0x202523))
                                    .border_1()
                                    .border_color(rgba(0xffffff18))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .gap(px(18.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("•  已暂停"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(28.0))
                                            .child(render_hero_vinyl_deck(
                                                &title_str,
                                                HeroDeckVariant::ObsidianDarkVinyl {
                                                    accent_rgb: cover_accent_from_title(&title_str),
                                                },
                                                0.90,
                                            ))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(28.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_ellipsis()
                                                            .child(title_str),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .text_color(rgb(0xd4d8e2))
                                                            .child(artist_str),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(muted)
                                                            .child(album_str),
                                                    )
                                                    .child(
                                                        div()
                                                            .mt(px(8.0))
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(10.0))
                                                            .child(
                                                                div()
                                                                    .id("nh-listen-btn")
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap(px(8.0))
                                                                    .px(px(18.0))
                                                                    .py(px(9.0))
                                                                    .rounded(px(8.0))
                                                                    .bg(rgb(0x2f6df6))
                                                                    .hover(|s| s.bg(rgb(0x3b82f6)))
                                                                    .text_size(px(13.0))
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(rgb(0xffffff))
                                                                    .cursor_pointer()
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        move |_, _, _| {
                                                                            act_play.dispatch(
                                                                                &LocalPagesAction::PlayTrack(
                                                                                    play_tid.clone(),
                                                                                ),
                                                                            );
                                                                        },
                                                                    )
                                                                    .child(
                                                                        ThemeIcon::new(
                                                                            ThemeIconSlot::PlaybackPlay,
                                                                        )
                                                                        .size(px(13.0))
                                                                        .color(rgb(0xffffff)),
                                                                    )
                                                                    .child("开始聆听"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .px(px(8.0))
                                                                    .py(px(4.0))
                                                                    .rounded(px(6.0))
                                                                    .border_1()
                                                                    .border_color(border_subtle)
                                                                    .text_size(px(10.5))
                                                                    .text_color(muted)
                                                                    .child("FLAC"),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("0:07"),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .h(px(3.0))
                                                    .rounded_full()
                                                    .bg(rgba(0xffffff1c))
                                                    .child(
                                                        div()
                                                            .w(gpui::relative(0.06))
                                                            .h_full()
                                                            .rounded_full()
                                                            .bg(rgb(0x3b82f6)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("3:00"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(280.0))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_size(px(46.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .line_height(px(48.0))
                                                    .child(track_count.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .pb(px(12.0))
                                                    .border_b_1()
                                                    .border_color(border_subtle)
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .text_color(muted)
                                                            .child("首私藏曲目"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .text_color(rgb(0x3b82f6))
                                                            .child("↗"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_size(px(12.5))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .text_color(muted)
                                                            .child(
                                                                ThemeIcon::new(
                                                                    ThemeIconSlot::NavigationAlbums,
                                                                )
                                                                .size(px(13.0))
                                                                .color(muted),
                                                            )
                                                            .child("专辑"),
                                                    )
                                                    .child(format!("{album_count}  >")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_size(px(12.5))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .text_color(muted)
                                                            .child(
                                                                ThemeIcon::new(
                                                                    ThemeIconSlot::NavigationArtists,
                                                                )
                                                                .size(px(13.0))
                                                                .color(muted),
                                                            )
                                                            .child("艺术家"),
                                                    )
                                                    .child(format!("{artist_count}  >")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_size(px(12.5))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .text_color(muted)
                                                            .child(ui_svg_icon(
                                                                ui_svgs::HOURGLASS,
                                                                px(13.0),
                                                                muted,
                                                            ))
                                                            .child("音乐时长"),
                                                    )
                                                    .child(format!("{total_minutes} 分钟")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("nh-shuffle-card")
                                            .p(px(18.0))
                                            .rounded(px(16.0))
                                            .bg(rgba(0x1e3a6e44))
                                            .border_1()
                                            .border_color(rgba(0x3b82f638))
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_shuffle.dispatch(
                                                    &LocalPagesAction::ShuffleAllTracks,
                                                );
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(17.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("不如，随心一首。"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(muted)
                                                            .child("下一首惊喜，交给偶然。"),
                                                    )
                                                    .child(
                                                        ThemeIcon::new(
                                                            ThemeIconSlot::LibraryShuffle,
                                                        )
                                                        .size(px(16.0))
                                                        .color(rgb(0x3b82f6)),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(0x3b82f6))
                                                    .child("01"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(20.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("最近轮换"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(14.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child("最近聆听"),
                                            )
                                            .child(
                                                div()
                                                    .pb(px(3.0))
                                                    .border_b_2()
                                                    .border_color(rgb(0x3b82f6))
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("最近添加"),
                                            )
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .h(px(28.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(border_subtle)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .child("↗"),
                                            ),
                                    ),
                            )
                            .child(rotation_grid),
                    )
                    .into_any_element()
            }
            HomeVariant::SoundFieldHome => {
                // `24_preset_paper.png`: Warm ivory 2-column split (left embedded player card + right `从一张专辑开始` + `聆听轨迹`)
                let title_str = hero_track
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "夜曲 (Twilight Nocturne)".into());
                let artist_str = hero_track
                    .map(|t| t.artist.clone())
                    .unwrap_or_else(|| "周杰伦".into());
                let album_str = hero_track
                    .map(|t| t.album.clone())
                    .unwrap_or_else(|| "十一月的萧邦 · Hi-Res".into());
                let cover_opt = hero_track.and_then(|t| t.cover_url.clone());
                let play_tid = hero_track.map(|t| t.id.clone()).unwrap_or_default();
                let sf_surface = if dark { rgb(0x202322) } else { rgb(0xfbfaf7) };
                let sf_border = if dark {
                    rgba(0xffffff18)
                } else {
                    rgba(0x0f172a12)
                };
                let sf_sage = rgb(0x397963);

                let left_dock = div()
                    .w(px(300.0))
                    .flex_shrink_0()
                    .p(px(20.0))
                    .rounded(px(20.0))
                    .bg(sf_surface)
                    .border_1()
                    .border_color(sf_border)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::LibraryPlaying)
                                            .size(px(13.0))
                                            .color(sf_sage),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(muted)
                                            .child("ECHO / 04"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(rgba(0x0f172a0d))
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("• 已暂停"),
                            ),
                    )
                    .child(CoverImg::new(cover_opt, px(258.0), px(14.0)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("此刻，耳边"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .text_size(px(21.0))
                                            .font_weight(FontWeight::BOLD)
                                            .line_height(px(27.0))
                                            .child(title_str),
                                    )
                                    .child(
                                        div().flex_shrink_0().pt(px(5.0)).child(
                                            ThemeIcon::new(ThemeIconSlot::PlaybackFavorite)
                                                .size(px(17.0))
                                                .color(muted),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(muted)
                                    .child(artist_str),
                            )
                            .child(div().text_size(px(11.5)).text_color(muted).child(album_str)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().text_color(sf_sage).child("FLAC"))
                            .child(div().text_color(muted).child("|  24 BIT  |  96 kHz")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(3.0))
                                    .rounded_full()
                                    .bg(rgba(0x0f172a18))
                                    .child(
                                        div()
                                            .w(gpui::relative(0.06))
                                            .h_full()
                                            .rounded_full()
                                            .bg(sf_sage),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("0:07")
                                    .child("3:00"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                    .size(px(14.0))
                                    .color(muted),
                            )
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                                    .size(px(16.0))
                                    .color(if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) }),
                            )
                            .child(
                                div()
                                    .id("sf-play-circle")
                                    .w(px(50.0))
                                    .h(px(50.0))
                                    .rounded_full()
                                    .bg(if dark { rgb(0xf8fafc) } else { rgb(0x111827) })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_play.dispatch(&LocalPagesAction::PlayTrack(
                                            play_tid.clone(),
                                        ));
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                            .size(px(18.0))
                                            .color(if dark {
                                                rgb(0x0f172a)
                                            } else {
                                                rgb(0xffffff)
                                            }),
                                    ),
                            )
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                                    .size(px(16.0))
                                    .color(if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) }),
                            )
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackListLoop)
                                    .size(px(14.0))
                                    .color(muted),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                    .size(px(14.0))
                                    .color(muted),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .h(px(4.0))
                                    .rounded_full()
                                    .bg(rgba(0x0f172a18))
                                    .child(
                                        div()
                                            .w(gpui::relative(0.70))
                                            .h_full()
                                            .rounded_full()
                                            .bg(sf_sage),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .left(gpui::relative(0.68))
                                            .top(px(-4.0))
                                            .size(px(12.0))
                                            .rounded_full()
                                            .bg(sf_sage)
                                            .border_2()
                                            .border_color(sf_surface),
                                    ),
                            )
                            .child(div().text_size(px(11.0)).text_color(muted).child("70%")),
                    )
                    .child(
                        div()
                            .pt(px(10.0))
                            .border_t_1()
                            .border_color(sf_border)
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackQueue)
                                            .size(px(12.0))
                                            .color(muted),
                                    )
                                    .child(format!("队列 {track_count}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(ui_svg_icon(ui_svgs::LYRICS_LINES, px(12.0), muted))
                                    .child("歌词"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(ui_svg_icon(
                                        ui_svgs::SLIDERS_HORIZONTAL,
                                        px(12.0),
                                        muted,
                                    ))
                                    .child("音频"),
                            ),
                    );

                let mut picks_grid = div().grid().grid_cols(4).gap(px(18.0)).w_full();
                for alb in m.albums.iter().take(4) {
                    let aid = alb.id.clone();
                    let act_a = self.actions.clone();
                    picks_grid = picks_grid.child(
                        div()
                            .id(SharedString::from(format!("sf-alb-{}", alb.id)))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_a.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                            })
                            .child(CoverImg::new(alb.cover_url.clone(), px(220.0), px(12.0)))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_ellipsis()
                                    .child(alb.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(format!("{} · {} 首", alb.artist, alb.track_count)),
                            ),
                    );
                }

                let mut sf_rows = div().flex().flex_col().gap(px(2.0)).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .pb(px(6.0))
                        .border_b_1()
                        .border_color(sf_border)
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(div().w(px(24.0)).child("#"))
                        .child(div().w(px(36.0)))
                        .child(div().flex_1().child("曲目 / 艺术家"))
                        .child(div().w(px(220.0)).child("专辑"))
                        .child(div().w(px(56.0)).child("时长"))
                        .child(div().w(px(28.0))),
                );
                for (ti, tr) in m.tracks.iter().take(4).enumerate() {
                    let tid = tr.id.clone();
                    let act_t = self.actions.clone();
                    sf_rows = sf_rows.child(
                        div()
                            .id(SharedString::from(format!("sf-tr-{ti}-{}", tr.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(sf_border)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_t.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                            })
                            .child(
                                div()
                                    .w(px(24.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(format!("{:02}", ti + 1)),
                            )
                            .child(CoverImg::new(tr.cover_url.clone(), px(36.0), px(6.0)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis()
                                            .child(tr.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .text_ellipsis()
                                            .child(tr.artist.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(220.0))
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .text_ellipsis()
                                    .child(tr.album.clone()),
                            )
                            .child(
                                div()
                                    .w(px(56.0))
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(format_mm_ss(tr.duration_sec)),
                            )
                            .child(
                                div()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(sf_border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                            .size(px(10.0))
                                            .color(muted),
                                    ),
                            ),
                    );
                }

                let right_col = div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(
                        div()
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
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("本地音乐库"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(30.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("夜深了"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sf-shuffle-pill")
                                    .px(px(16.0))
                                    .py(px(9.0))
                                    .rounded_full()
                                    .bg(sf_sage.opacity(0.14))
                                    .border_1()
                                    .border_color(sf_sage.opacity(0.28))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_shuffle.dispatch(&LocalPagesAction::ShuffleAllTracks);
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                            .size(px(14.0))
                                            .color(sf_sage),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("随心播放"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(22.0))
                            .rounded(px(18.0))
                            .bg(sf_surface)
                            .border_1()
                            .border_color(sf_border)
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_size(px(16.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("从一张专辑开始"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(muted)
                                                    .child("ALBUM PICKS"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(26.0))
                                                    .h(px(26.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(sf_border)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .child("←"),
                                            )
                                            .child(
                                                div()
                                                    .w(px(26.0))
                                                    .h(px(26.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(sf_border)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .child("→"),
                                            )
                                            .child(
                                                div()
                                                    .ml(px(4.0))
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child("全部专辑 ↗"),
                                            ),
                                    ),
                            )
                            .child(picks_grid),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(17.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("聆听轨迹"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .child("查看全部 ↗"),
                                    ),
                            )
                            .child(
                                div().flex().flex_row().items_center().child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .p(px(3.0))
                                        .rounded(px(10.0))
                                        .bg(rgba(0x0f172a09))
                                        .border_1()
                                        .border_color(sf_border)
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(7.0))
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .child("最近收听 0"),
                                        )
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(7.0))
                                                .bg(sf_surface)
                                                .border_1()
                                                .border_color(sf_border)
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(sf_sage)
                                                .child(format!("新近入库 {track_count}")),
                                        ),
                                ),
                            )
                            .child(sf_rows),
                    );

                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(28.0))
                    .max_w(px(1420.0))
                    .w_full()
                    .mx_auto()
                    .child(left_dock)
                    .child(right_col)
                    .into_any_element()
            }
        };

        let act_locate = self.actions.clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("lp-home-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(36.0))
                    .pt(px(24.0))
                    .pb(px(124.0))
                    .child(page_content),
            )
            .when(matches!(variant, HomeVariant::LocalHome), |d| {
                d.child(
                    div()
                        .id("home-locate-fab")
                        .absolute()
                        .right(px(22.0))
                        .bottom(px(94.0))
                        .w(px(40.0))
                        .h(px(40.0))
                        .rounded_full()
                        .bg(card_surface)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_locate.dispatch(&LocalPagesAction::PlayAllTracks);
                        })
                        .child(ui_svg_icon(
                            ui_svgs::CROSSHAIR_TARGET,
                            px(17.0),
                            rgb(0x60a5fa),
                        )),
                )
            })
            .into_any_element()
    }

    fn render_song_list(
        &self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search_focus = window
            .use_keyed_state("sl-search-focus", cx, |_, app| app.focus_handle())
            .read(cx)
            .clone();
        let row_hover = if dark {
            rgba(0xffffff0c)
        } else {
            rgba(0x0f172a0a)
        };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0x161922aa)
        } else {
            rgba(0xffffffd8)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a09)
        };
        let active_row_bg = if dark {
            rgba(0x2563eb26)
        } else {
            rgba(0x2563eb16)
        };
        let active_row_border = if dark {
            rgba(0x60a5fa68)
        } else {
            rgba(0x2563eb66)
        };

        // Dedicated editorial magazine Bento layout for `流派` (`35_genres.png`)
        if matches!(
            self.model.detail_section,
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
        ) {
            let act_search_g = self.actions.clone();
            let act_sort_g = self.actions.clone();
            let fallback_genres: Vec<(&str, usize)> = vec![
                ("Classical", 3),
                ("Mandopop", 3),
                ("Pop", 2),
                ("Rock", 2),
                ("Electronic", 1),
                ("Vocal", 1),
            ];
            let items: Vec<(String, usize)> = if self.model.genres.len() >= 6 {
                self.model
                    .genres
                    .iter()
                    .take(6)
                    .map(|g| (g.name.clone(), g.track_count))
                    .collect()
            } else {
                let mut combined: Vec<(String, usize)> = self
                    .model
                    .genres
                    .iter()
                    .map(|g| (g.name.clone(), g.track_count))
                    .collect();
                for (name, cnt) in fallback_genres {
                    if !combined.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                        combined.push((name.to_string(), cnt));
                    }
                    if combined.len() >= 6 {
                        break;
                    }
                }
                combined
            };

            let render_genre_card = |idx: usize, name: String, count: usize, wide: bool| {
                let gname = name.clone();
                let act_g = self.actions.clone();
                let (grad_a, grad_b) = match idx % 6 {
                    0 => (
                        hsla_from_rgb_u8(34, 38, 48, 0.96),
                        hsla_from_rgb_u8(16, 18, 24, 0.98),
                    ),
                    1 => (
                        hsla_from_rgb_u8(40, 36, 46, 0.96),
                        hsla_from_rgb_u8(18, 17, 22, 0.98),
                    ),
                    2 => (
                        hsla_from_rgb_u8(30, 40, 50, 0.96),
                        hsla_from_rgb_u8(15, 19, 26, 0.98),
                    ),
                    3 => (
                        hsla_from_rgb_u8(44, 34, 38, 0.96),
                        hsla_from_rgb_u8(20, 16, 18, 0.98),
                    ),
                    4 => (
                        hsla_from_rgb_u8(28, 38, 52, 0.96),
                        hsla_from_rgb_u8(14, 18, 26, 0.98),
                    ),
                    _ => (
                        hsla_from_rgb_u8(38, 38, 42, 0.96),
                        hsla_from_rgb_u8(18, 18, 22, 0.98),
                    ),
                };
                let mut card = div()
                    .id(SharedString::from(format!("genre-bento-{idx}-{name}")))
                    .relative()
                    .h(px(236.0))
                    .rounded(px(16.0))
                    .overflow_hidden()
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(grad_a, 0.0),
                        linear_color_stop(grad_b, 1.0),
                    ))
                    .border_1()
                    .border_color(rgba(0xffffff16))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgba(0xffffff38)))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_g.dispatch(&LocalPagesAction::SelectGenre(gname.clone()));
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    // Subtle monochrome vinyl/disc motif behind title
                    .child(
                        div()
                            .absolute()
                            .w(px(176.0))
                            .h(px(176.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xffffff0f))
                            .bg(rgba(0xffffff05))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(116.0))
                                    .h(px(116.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgba(0xffffff0c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgba(0xffffff14)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .font_family("Georgia")
                            .text_size(px(if wide { 34.0 } else { 26.0 }))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xf8fafc))
                            .child(name),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(18.0))
                            .bottom(px(14.0))
                            .text_size(px(11.0))
                            .text_color(rgba(0xffffff78))
                            .child(format!("{count} 首歌曲")),
                    );
                card = if wide {
                    card.w(gpui::relative(0.48))
                } else {
                    card.flex_1()
                };
                card
            };

            let row1 = div()
                .flex()
                .flex_row()
                .gap(px(16.0))
                .w_full()
                .child(render_genre_card(0, items[0].0.clone(), items[0].1, true))
                .child(render_genre_card(1, items[1].0.clone(), items[1].1, false))
                .child(render_genre_card(2, items[2].0.clone(), items[2].1, false));

            let row2 = div()
                .flex()
                .flex_row()
                .gap(px(16.0))
                .w_full()
                .child(render_genre_card(3, items[3].0.clone(), items[3].1, false))
                .child(render_genre_card(4, items[4].0.clone(), items[4].1, true))
                .child(render_genre_card(5, items[5].0.clone(), items[5].1, false));

            return div()
                .id("lp-genres-scroll")
                .size_full()
                .overflow_y_scroll()
                .px(px(48.0))
                .pt(px(24.0))
                .pb(px(116.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(20.0))
                        .max_w(px(1240.0))
                        .w_full()
                        .mx_auto()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family("Georgia")
                                        .text_size(px(42.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child("流派"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(14.0))
                                        .child(
                                            div()
                                                .id("genres-new-btn")
                                                .px(px(12.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .cursor_pointer()
                                                .child("+  新建流派"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(ui_svg_icon(
                                                    ui_svgs::NETWORK_NODES,
                                                    px(13.5),
                                                    muted,
                                                ))
                                                .child("流派层级与整理"),
                                        )
                                        .child(
                                            div().w(px(210.0)).child(
                                                SearchField::new(
                                                    "genre-search",
                                                    self.model.search_query.clone(),
                                                )
                                                .placeholder("搜索流派")
                                                .track_focus(search_focus)
                                                .on_change(move |q, _w, _cx| {
                                                    act_search_g.dispatch(
                                                        &LocalPagesAction::SetSearchQuery(q),
                                                    );
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div().flex().flex_row().items_center().child(
                                div()
                                    .id("genre-sort-pill")
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if dark { rgb(0xe2e8f0) } else { rgb(0x1e293b) })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_sort_g.dispatch(&LocalPagesAction::CycleSortOrder);
                                    })
                                    .child("按歌曲数量  ▾"),
                            ),
                        )
                        .child(row1)
                        .child(row2),
                )
                .into_any_element();
        }

        let tracks = self.model.tracks.clone();
        let selected_ranges = self.selection.selected_ranges.clone();
        let active_track_id = self.model.active_track_id.clone();
        let actions_row = self.actions.clone();
        let act_search = self.actions.clone();
        let act_play_all = self.actions.clone();
        let act_shuffle = self.actions.clone();
        let act_refresh = self.actions.clone();
        let act_manage = self.actions.clone();
        let act_filter = self.actions.clone();
        let act_online = self.actions.clone();
        let act_sort = self.actions.clone();
        let act_tags = self.actions.clone();
        let act_focus = self.actions.clone();
        let act_reread = self.actions.clone();

        let query_lc = self.model.search_query.trim().to_lowercase();
        let filtered: Vec<(usize, LibraryTrackItem)> = tracks
            .into_iter()
            .enumerate()
            .filter(|(_, t)| {
                query_lc.is_empty()
                    || t.title.to_lowercase().contains(&query_lc)
                    || t.artist.to_lowercase().contains(&query_lc)
                    || t.album.to_lowercase().contains(&query_lc)
            })
            .collect();

        let filtered_count = filtered.len();
        let _vis_range = compute_virtual_table_range(
            filtered_count,
            0.0,
            600.0,
            0.0,
            SONG_LIST_ROW_HEIGHT_PX as f32,
            SONG_LIST_OVERSCAN_ROWS,
        );
        let _est_cols =
            estimate_grid_columns(self.model.viewport_width_px, self.model.viewport_width_px);

        let sort_label = if self.model.sort_label.is_empty() {
            "名称 A-Z".to_string()
        } else {
            self.model.sort_label.clone()
        };

        let render_az_rail = |present: std::collections::HashSet<char>, active_char: char| {
            let mut rail = div()
                .w(px(24.0))
                .flex_shrink_0()
                .self_center()
                .py(px(8.0))
                .rounded_full()
                .bg(if dark {
                    rgba(0x161922c8)
                } else {
                    rgba(0xffffffd4)
                })
                .border_1()
                .border_color(border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0));
            for ch in 'A'..='Z' {
                let is_active = ch == active_char;
                let has_item = present.contains(&ch);
                rail = rail.child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(9.0))
                        .font_weight(if is_active || has_item {
                            FontWeight::BOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .bg(if is_active {
                            rgb(0x3b82f6)
                        } else {
                            rgba(0x00000000)
                        })
                        .text_color(if is_active {
                            rgb(0xffffff)
                        } else if has_item {
                            if dark { rgb(0xe2e8f0) } else { rgb(0x1e293b) }
                        } else {
                            muted.opacity(0.45)
                        })
                        .child(ch.to_string()),
                );
            }
            rail
        };

        let search_bar = |show_online_toggle: bool| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(36.0))
                .px(px(12.0))
                .gap(px(8.0))
                .rounded_full()
                .bg(if dark {
                    rgba(0x10141ee0)
                } else {
                    rgba(0xffffffe8)
                })
                .border_1()
                .border_color(if dark {
                    rgba(0x3b82f636)
                } else {
                    rgba(0x0f172a1c)
                })
                .child(
                    div()
                        .w(px(if show_online_toggle { 276.0 } else { 268.0 }))
                        .child(
                            SearchField::new("sl-search", self.model.search_query.clone())
                                .placeholder("搜索歌曲、歌手、专辑或文件夹")
                                .track_focus(search_focus.clone())
                                .on_change(move |q, _w, _cx| {
                                    act_search.dispatch(&LocalPagesAction::SetSearchQuery(q));
                                }),
                        ),
                )
                .when(show_online_toggle, |this| {
                    let online_on = self.model.online_search_enabled;
                    let act_on = act_online.clone();
                    this.child(div().w(px(1.0)).h(px(16.0)).bg(border_subtle))
                        .child(
                            div()
                                .id("sl-online-search-toggle")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_on.dispatch(&LocalPagesAction::ToggleOnlineSearch);
                                })
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if dark {
                                            rgb(0xdbe2f0)
                                        } else {
                                            rgb(0x334155)
                                        })
                                        .child("网络搜索"),
                                )
                                .child(
                                    div()
                                        .w(px(34.0))
                                        .h(px(19.0))
                                        .rounded_full()
                                        .px(px(2.0))
                                        .bg(if online_on {
                                            rgb(0x3b82f6)
                                        } else if dark {
                                            rgba(0xffffff24)
                                        } else {
                                            rgba(0x0f172a24)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .when(!online_on, |s| s.justify_start())
                                        .child(
                                            div().size(px(15.0)).rounded_full().bg(rgb(0xffffff)),
                                        ),
                                ),
                        )
                })
        };

        let header: AnyElement = match self.model.song_display_mode {
            SongListDisplayMode::Table => div()
                .flex()
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(30.0))
                                .font_weight(FontWeight::BOLD)
                                .line_height(px(34.0))
                                .child("本地音乐"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id("sl-play-all")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .px(px(15.0))
                                        .py(px(7.0))
                                        .rounded_full()
                                        .bg(pill_bg)
                                        .border_1()
                                        .border_color(border_subtle)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                            act_play_all.dispatch(&LocalPagesAction::PlayAllTracks);
                                        })
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                .size(px(12.0)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child("播放全部"),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("sl-shuffle")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .px(px(15.0))
                                        .py(px(7.0))
                                        .rounded_full()
                                        .bg(pill_bg)
                                        .border_1()
                                        .border_color(border_subtle)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                            act_shuffle
                                                .dispatch(&LocalPagesAction::ShuffleAllTracks);
                                        })
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                .size(px(12.0)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child("随机播放"),
                                        ),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("sl-refresh-btn")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(pill_bg))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                })
                                .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                        )
                        .child(
                            div()
                                .id("sl-manage-pill")
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded_full()
                                .bg(pill_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_manage.dispatch(&LocalPagesAction::OpenImportSettings);
                                })
                                .child(ui_svg_icon(ui_svgs::SLIDERS_HORIZONTAL, px(13.0), muted))
                                .child("库管理  ⌄"),
                        )
                        .child(
                            div()
                                .id("sl-filter-pill")
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded_full()
                                .bg(pill_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_filter.dispatch(&LocalPagesAction::SetDetailSection(
                                        LibraryDetailSection::MusicFocus,
                                    ));
                                })
                                .child(ui_svg_icon(ui_svgs::FILTER_FUNNEL, px(13.0), muted))
                                .child("筛选器  ⌄"),
                        )
                        .child(search_bar(true)),
                )
                .into_any_element(),
            SongListDisplayMode::FolderGrid => div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(30.0))
                                .font_weight(FontWeight::BOLD)
                                .child("文件夹"),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(muted)
                                .child("共 1 个文件夹"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("sl-folder-refresh")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(pill_bg))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                })
                                .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                        )
                        .child(search_bar(false)),
                )
                .into_any_element(),
            SongListDisplayMode::AlbumGrid | SongListDisplayMode::ArtistGrid => {
                let is_album = self.model.song_display_mode == SongListDisplayMode::AlbumGrid;
                let heading = if is_album { "专辑" } else { "艺术家" };
                let count_text = if is_album {
                    format!("共 {} 张专辑", self.model.albums.len())
                } else {
                    format!("共 {} 位艺术家", self.model.artists.len())
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(muted)
                                    .child(count_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("sl-sort-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(px(9.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(16.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_sort.dispatch(&LocalPagesAction::CycleSortOrder);
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(sort_label),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(muted).child("⌄")),
                            )
                            .child(
                                div()
                                    .id("sl-genre-filter-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(px(9.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_filter.dispatch(&LocalPagesAction::SetDetailSection(
                                            LibraryDetailSection::GenreBrowse,
                                        ));
                                    })
                                    .child(
                                        self.model
                                            .active_genre
                                            .clone()
                                            .unwrap_or_else(|| "全部流派（输入筛选）".into()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sl-grid-refresh")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pill_bg))
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                    })
                                    .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                            )
                            .child(search_bar(false)),
                    )
                    .into_any_element()
            }
        };

        let table_utility_cards: Option<AnyElement> = if self.model.song_display_mode
            == SongListDisplayMode::Table
        {
            let focus_open = self.model.detail_section == LibraryDetailSection::MusicFocus;
            let tags_open = self.model.detail_section == LibraryDetailSection::MusicTags;
            Some(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(14.0))
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .px(px(18.0))
                            .py(px(14.0))
                            .rounded(px(12.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .child("音乐库标签"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .id("sl-reread-tags")
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_reread
                                                    .dispatch(&LocalPagesAction::RefreshLibrary);
                                            })
                                            .child("重新读取标签"),
                                    )
                                    .child(
                                        div()
                                            .id("sl-manage-tags")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(8.0))
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_tags.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        if tags_open {
                                                            LibraryDetailSection::Tracks
                                                        } else {
                                                            LibraryDetailSection::MusicTags
                                                        },
                                                    ),
                                                );
                                            })
                                            .child(if tags_open {
                                                "收起标签"
                                            } else {
                                                "管理标签"
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px(px(18.0))
                            .py(px(14.0))
                            .rounded(px(12.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::BOLD)
                                            .child("Focus"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("组合音乐库条件，或打开保存的查询。"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sl-toggle-focus")
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_focus.dispatch(&LocalPagesAction::SetDetailSection(
                                            if focus_open {
                                                LibraryDetailSection::Tracks
                                            } else {
                                                LibraryDetailSection::MusicFocus
                                            },
                                        ));
                                    })
                                    .child(if focus_open {
                                        "收起 Focus"
                                    } else {
                                        "展开 Focus"
                                    }),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let body: AnyElement = match self.model.song_display_mode {
            SongListDisplayMode::Table => {
                let items_arc = Arc::new(filtered);
                let ranges_arc = Arc::new(selected_ranges);
                let active_id_arc = Arc::new(active_track_id);
                let col_head = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px(px(22.0))
                    .py(px(12.0))
                    .gap(px(14.0))
                    .border_b_1()
                    .border_color(border_subtle)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(div().w(px(34.0)).child("#"))
                    .child(div().w(px(40.0)))
                    .child(div().flex_1().child("标题"))
                    .child(div().w(px(300.0)).child("专辑"))
                    .child(div().w(px(148.0)).flex().justify_end().child("时长"));

                let table = VirtualTable::new(
                    "sl-virtual-table",
                    items_arc.len(),
                    move |range, _w, _cx| {
                        range
                            .filter_map(|idx| items_arc.get(idx).map(|pair| (idx, pair)))
                            .map(|(idx, (orig_idx, track))| {
                                let is_sel = ranges_arc
                                    .iter()
                                    .any(|&(s, e)| *orig_idx >= s && *orig_idx < e);
                                let is_active = active_id_arc.as_deref() == Some(track.id.as_str());
                                let tid = track.id.clone();
                                let act = actions_row.clone();
                                let fmt_badge = if track.format_badge.trim().is_empty() {
                                    "FLAC · 96 kHz · 24 bit".to_string()
                                } else {
                                    track.format_badge.clone()
                                };
                                let total_secs = track.duration_sec.max(0.0).floor() as u64;
                                let dur_padded =
                                    format!("{:02}:{:02}", total_secs / 60, total_secs % 60);

                                let mut row = div()
                                    .id(SharedString::from(format!("sl-row-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(SONG_LIST_ROW_HEIGHT_PX as f32))
                                    .w_full()
                                    .px(px(14.0))
                                    .gap(px(14.0))
                                    .rounded(px(10.0))
                                    .bg(if is_active {
                                        active_row_bg
                                    } else if is_sel {
                                        rgba(0x3b82f618)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .hover(move |s| if is_active { s } else { s.bg(row_hover) })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                                    });
                                if is_active {
                                    row = row.border_1().border_color(active_row_border);
                                }
                                div().px(px(8.0)).w_full().child(
                                    row.child(div().w(px(34.0)).flex().items_center().child(
                                        if is_active {
                                            ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                                .size(px(15.0))
                                                .color(rgb(0x60a5fa))
                                                .into_any_element()
                                        } else {
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .child(format!("{}", idx + 1))
                                                .into_any_element()
                                        },
                                    ))
                                    .child(CoverImg::new(
                                        track.cover_url.clone(),
                                        px(40.0),
                                        px(8.0),
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(13.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(if is_active {
                                                                rgb(0x60a5fa)
                                                            } else if dark {
                                                                rgb(0xf8fafc)
                                                            } else {
                                                                rgb(0x0f172a)
                                                            })
                                                            .text_ellipsis()
                                                            .child(track.title.clone()),
                                                    )
                                                    .when(track.explicit, |d| {
                                                        d.child(ExplicitBadge)
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .text_ellipsis()
                                                    .child(track.artist.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(300.0))
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .text_ellipsis()
                                            .child(track.album.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(148.0))
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(if dark {
                                                        rgb(0xcbd5e1)
                                                    } else {
                                                        rgb(0x334155)
                                                    })
                                                    .child(dur_padded),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(muted.opacity(0.8))
                                                    .child(fmt_badge),
                                            ),
                                    ),
                                )
                            })
                            .collect()
                    },
                )
                .scroll_handle(self.table_scroll.clone());

                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .rounded(px(14.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .overflow_hidden()
                    .child(col_head)
                    .child(div().flex_1().min_h(px(0.0)).py(px(6.0)).child(table))
                    .into_any_element()
            }
            SongListDisplayMode::AlbumGrid => {
                let albums_filtered: Vec<AlbumSummaryItem> = self
                    .model
                    .albums
                    .iter()
                    .filter(|a| {
                        query_lc.is_empty()
                            || a.title.to_lowercase().contains(&query_lc)
                            || a.artist.to_lowercase().contains(&query_lc)
                    })
                    .cloned()
                    .collect();
                let mut present_letters = std::collections::HashSet::new();
                for alb in &albums_filtered {
                    if let Some(c) = alb.title.chars().next() {
                        let up = c.to_ascii_uppercase();
                        if up.is_ascii_alphabetic() {
                            present_letters.insert(up);
                        } else {
                            present_letters.insert('G');
                        }
                    }
                }
                let mut grid = div().grid().grid_cols(6).gap(px(18.0)).w_full();
                for (idx, alb) in albums_filtered.iter().enumerate() {
                    let aid = alb.id.clone();
                    let act = self.actions.clone();
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("sl-grid-card-{idx}")))
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                            })
                            .child(CoverImg::new(alb.cover_url.clone(), px(204.0), px(12.0)))
                            .child(
                                div()
                                    .mt(px(4.0))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_ellipsis()
                                    .child(alb.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .text_ellipsis()
                                    .child(alb.artist.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted.opacity(0.8))
                                    .child(format!(
                                        "{} · {} 首",
                                        alb.release_date.as_deref().unwrap_or("发行时间未知"),
                                        alb.track_count
                                    )),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .size_full()
                    .child(
                        div()
                            .id("sl-album-grid-scroll")
                            .flex_1()
                            .h_full()
                            .overflow_y_scroll()
                            .pb(px(92.0))
                            .child(grid),
                    )
                    .child(render_az_rail(present_letters, 'G'))
                    .into_any_element()
            }
            SongListDisplayMode::ArtistGrid => {
                let artists_filtered: Vec<ArtistProfileModel> = self
                    .model
                    .artists
                    .iter()
                    .filter(|a| query_lc.is_empty() || a.name.to_lowercase().contains(&query_lc))
                    .cloned()
                    .collect();
                let mut present_letters = std::collections::HashSet::new();
                for art in &artists_filtered {
                    if let Some(c) = art.name.chars().next() {
                        let up = c.to_ascii_uppercase();
                        if up.is_ascii_alphabetic() {
                            present_letters.insert(up);
                        } else {
                            present_letters.insert('C');
                        }
                    }
                }
                let mut grid = div().grid().grid_cols(6).gap(px(16.0)).w_full();
                for (idx, art) in artists_filtered.iter().enumerate() {
                    let aid = art.id.clone();
                    let act = self.actions.clone();
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("sl-artist-card-{idx}")))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .rounded(px(14.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgba(0x3b82f655)))
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act.dispatch(&LocalPagesAction::OpenArtist(aid.clone()));
                            })
                            .child(CoverImg::new(art.cover_url.clone(), px(152.0), px(10.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_ellipsis()
                                            .child(art.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(format!("{} 首", art.track_count)),
                                    ),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .size_full()
                    .child(
                        div()
                            .id("sl-artist-grid-scroll")
                            .flex_1()
                            .h_full()
                            .overflow_y_scroll()
                            .pb(px(92.0))
                            .child(grid),
                    )
                    .child(render_az_rail(present_letters, 'C'))
                    .into_any_element()
            }
            SongListDisplayMode::FolderGrid => {
                let first_cover = self.model.tracks.first().and_then(|t| t.cover_url.clone());
                let total = self.model.total_library_tracks.max(self.model.tracks.len());
                let act_folder = self.actions.clone();
                div()
                    .id("sl-folder-grid-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .pb(px(96.0))
                    .child(
                        div().flex().flex_row().flex_wrap().gap(px(20.0)).child(
                            div()
                                .id("sl-folder-card-0")
                                .w(px(222.0))
                                .p(px(14.0))
                                .rounded(px(16.0))
                                .bg(card_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .hover(|s| s.border_color(rgba(0x3b82f655)))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_folder.dispatch(&LocalPagesAction::SetDisplayMode(
                                        SongListDisplayMode::Table,
                                    ));
                                })
                                .child(CoverImg::new(first_cover, px(192.0), px(12.0)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::BOLD)
                                                .child("media-library"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .child(format!("{total} 首")),
                                        ),
                                ),
                        ),
                    )
                    .into_any_element()
            }
        };

        let mut panel_detail: Option<AnyElement> = None;
        match self.model.detail_section {
            LibraryDetailSection::AlbumDetail => {
                if let Some(alb) = &self.model.selected_album {
                    panel_detail = Some(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(18.0))
                            .p(px(18.0))
                            .rounded(px(16.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .child(CoverImg::new(alb.cover_url.clone(), px(96.0), px(12.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x4b82ff))
                                            .child("ALBUM"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child(alb.title.clone()),
                                    )
                                    .child(div().text_size(px(13.0)).text_color(muted).child(
                                        format!(
                                            "{} · {} · {} 首曲目",
                                            alb.artist,
                                            alb.release_date.as_deref().unwrap_or("发行时间未知"),
                                            alb.track_count
                                        ),
                                    )),
                            )
                            .into_any_element(),
                    );
                }
            }
            LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                if let Some(art) = &self.model.selected_artist {
                    let identity_active =
                        self.model.detail_section == LibraryDetailSection::ArtistIdentity;
                    let tab_btn = |id: &'static str, title: String, active: bool| {
                        let mut d = div()
                            .id(id)
                            .pb(px(8.0))
                            .text_size(px(13.0))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { rgb(0xf8fafc) } else { muted })
                            .child(title);
                        if active {
                            d = d.border_b_2().border_color(rgb(0x3b82f6));
                        }
                        d
                    };
                    panel_detail = Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .p(px(18.0))
                            .rounded(px(16.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(22.0))
                                    .border_b_1()
                                    .border_color(border_subtle)
                                    .child(tab_btn(
                                        "art-tab-ov",
                                        "概览".to_string(),
                                        !identity_active,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-alb",
                                        format!("专辑 {}", art.album_count),
                                        false,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-trk",
                                        format!("歌曲 {}", art.track_count),
                                        false,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-id",
                                        "人物身份".to_string(),
                                        identity_active,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(16.0))
                                    .child(CoverImg::new(art.cover_url.clone(), px(76.0), px(12.0)))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(22.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(art.name.clone()),
                                            )
                                            .child(
                                                div().text_size(px(12.0)).text_color(muted).child(
                                                    format!(
                                                        "在音乐库中 · {} 张专辑 · {} 首歌曲{}",
                                                        art.album_count,
                                                        art.track_count,
                                                        if art.aliases.is_empty() {
                                                            String::new()
                                                        } else {
                                                            format!(
                                                                " · 别名 {}",
                                                                art.aliases.join(" / ")
                                                            )
                                                        }
                                                    ),
                                                ),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace => {
                let mut row = div().flex().flex_row().flex_wrap().gap(px(8.0));
                for g in self.model.genres.iter().take(12) {
                    let gname = g.name.clone();
                    let act_g = self.actions.clone();
                    row = row.child(
                        BohrButton::new(
                            format!("genre-{}", g.name),
                            format!("{} ({})", g.name, g.track_count),
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_ev, _w, _cx| {
                            act_g.dispatch(&LocalPagesAction::SelectGenre(gname.clone()));
                        }),
                    );
                }
                panel_detail = Some(row.into_any_element());
            }
            LibraryDetailSection::MusicFocus => {
                panel_detail = Some(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .text_size(px(12.5))
                        .child(format!(
                            "已启用 Focus 条件：{} 条 · 当前已选 {} 首曲目",
                            self.model.focus_rules.len(),
                            self.selection.selected_count()
                        ))
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicExploration => {
                panel_detail = Some(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .child(format!(
                            "音乐探索推荐架：{}",
                            self.model.exploration_shelves.len()
                        ))
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicTags => {
                let mut tag_row = div().flex().flex_row().flex_wrap().gap(px(8.0));
                for (tag, count) in self.model.tags.iter().take(16) {
                    tag_row = tag_row.child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded_full()
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .child(format!("{tag} ({count})")),
                    );
                }
                panel_detail = Some(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(format!("已索引标签：{} 个", self.model.tags.len())),
                        )
                        .child(tag_row)
                        .into_any_element(),
                );
            }
            LibraryDetailSection::PersonalRatings | LibraryDetailSection::PersonalPreferences => {
                panel_detail = Some(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .child("个人评分与偏好筛选已启用")
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicVersions => {
                panel_detail = Some(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .child("多版本与母带发行矩阵")
                        .into_any_element(),
                );
            }
            LibraryDetailSection::Tracks => {}
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .size_full()
            .px(px(48.0))
            .pt(px(20.0))
            .pb(px(96.0))
            .child(header)
            .when_some(table_utility_cards, |this, el| this.child(el))
            .when_some(panel_detail, |this, el| this.child(el))
            .child(div().flex_1().min_h(px(0.0)).child(body))
            .into_any_element()
    }

    fn render_playlists(&self, dark: bool) -> AnyElement {
        let act_new = self.actions.clone();
        let act_agg = self.actions.clone();
        let act_import = self.actions.clone();
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0x161922b8)
        } else {
            rgba(0xffffffe8)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a09)
        };

        let mut grid = div().flex().flex_row().flex_wrap().gap(px(14.0));
        for p in &self.model.playlists {
            let pid = p.id.clone();
            let act_open = self.actions.clone();
            let badge_label = if p.is_aggregate { "聚合" } else { "应用" };
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("pl-card-{}", p.id)))
                    .w(px(308.0))
                    .h(px(74.0))
                    .px(px(14.0))
                    .rounded(px(14.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .hover(|s| s.border_color(rgba(0x3b82f655)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act_open.dispatch(&LocalPagesAction::OpenPlaylist(pid.clone()));
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .min_w(px(0.0))
                            .flex_1()
                            .child(
                                div()
                                    .w(px(46.0))
                                    .h(px(46.0))
                                    .flex_shrink_0()
                                    .rounded(px(10.0))
                                    .bg(if dark {
                                        rgba(0xffffff0d)
                                    } else {
                                        rgba(0x0f172a0a)
                                    })
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(ui_svg_icon(
                                        if p.is_aggregate {
                                            ui_svgs::NETWORK_NODES
                                        } else {
                                            ui_svgs::MUSIC_NOTE
                                        },
                                        px(18.0),
                                        muted,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(rgba(0x3b82f620))
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x60a5fa))
                                                    .child(badge_label),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_ellipsis()
                                                    .child(p.title.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(format!("{} 首", p.track_count)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui_svg_icon(ui_svgs::TRASH, px(14.0), muted.opacity(0.65))),
                    ),
            );
        }

        div()
            .id("lp-playlists-scroll")
            .flex()
            .flex_col()
            .gap(px(18.0))
            .size_full()
            .overflow_y_scroll()
            .px(px(48.0))
            .pt(px(24.0))
            .pb(px(116.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .text_size(px(30.0))
                            .font_weight(FontWeight::BOLD)
                            .child("歌单"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("pl-new-btn")
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .rounded(px(9.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_new.dispatch(&LocalPagesAction::CreatePlaylist {
                                            aggregate: false,
                                        });
                                    })
                                    .child(div().text_size(px(13.0)).child("+"))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("新建歌单"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("pl-new-agg-btn")
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .rounded(px(9.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_agg.dispatch(&LocalPagesAction::CreatePlaylist {
                                            aggregate: true,
                                        });
                                    })
                                    .child(ui_svg_icon(ui_svgs::NETWORK_NODES, px(13.5), muted))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("新建聚合歌单"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("pl-import-ext-btn")
                                    .px(px(15.0))
                                    .py(px(8.0))
                                    .rounded(px(9.0))
                                    .bg(rgb(0x2563eb))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                                    })
                                    .child(ui_svg_icon(
                                        ui_svgs::DOWNLOAD_TRAY,
                                        px(13.5),
                                        rgb(0xffffff),
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("导入外部歌单"),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .child(
                        div()
                            .w(px(268.0))
                            .h(px(34.0))
                            .px(px(14.0))
                            .rounded_full()
                            .bg(if dark {
                                rgba(0x10141ee0)
                            } else {
                                rgba(0xffffffe8)
                            })
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                                    .size(px(13.0))
                                    .color(muted),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child("搜索歌单名称或类型"),
                            ),
                    ),
            )
            .child(grid)
            .into_any_element()
    }

    fn render_recent(&self, dark: bool) -> AnyElement {
        let act_play_all = self.actions.clone();
        let act_shuffle = self.actions.clone();
        let act_refresh = self.actions.clone();
        let act_scope = self.actions.clone();
        let next_scope = if self.model.recent_scope == RecentScope::All {
            RecentScope::Device
        } else {
            RecentScope::All
        };
        let scope_label = match self.model.recent_scope {
            RecentScope::All => "全平台  ⌄",
            RecentScope::Device => "此设备  ⌄",
        };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0x161922aa)
        } else {
            rgba(0xffffffd8)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a09)
        };

        let body: AnyElement = if self.model.recent_tracks.is_empty() {
            div()
                .flex_1()
                .min_h(px(460.0))
                .w_full()
                .rounded(px(16.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(ui_svg_icon(ui_svgs::WAVEFORM, px(36.0), muted.opacity(0.6)))
                .child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .child("暂无播放记录"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child("播放歌曲后，记录会显示在这里。"),
                )
                .into_any_element()
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(10.0))
                .rounded(px(16.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_subtle);
            for (idx, t) in self.model.recent_tracks.iter().take(50).enumerate() {
                let tid = t.id.clone();
                let act = self.actions.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("rec-row-{idx}-{}", t.id)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .hover(|s| {
                            s.bg(if dark {
                                rgba(0xffffff0b)
                            } else {
                                rgba(0x0f172a08)
                            })
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                        })
                        .child(CoverImg::new(t.cover_url.clone(), px(40.0), px(7.0)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_ellipsis()
                                        .child(t.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .text_ellipsis()
                                        .child(t.artist.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(220.0))
                                .text_size(px(12.0))
                                .text_color(muted)
                                .text_ellipsis()
                                .child(t.album.clone()),
                        )
                        .child(
                            div()
                                .w(px(56.0))
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(format_mm_ss(t.duration_sec)),
                        ),
                );
            }
            list.into_any_element()
        };

        div()
            .id("lp-recent-scroll")
            .flex()
            .flex_col()
            .gap(px(18.0))
            .size_full()
            .overflow_y_scroll()
            .px(px(48.0))
            .pt(px(24.0))
            .pb(px(116.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(34.0))
                                    .child("最近播放"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("rec-play-all")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(15.0))
                                            .py(px(7.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_play_all
                                                    .dispatch(&LocalPagesAction::PlayAllTracks);
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("播放全部"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("rec-shuffle")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(15.0))
                                            .py(px(7.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_shuffle
                                                    .dispatch(&LocalPagesAction::ShuffleAllTracks);
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("随机播放"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("rec-refresh")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                    })
                                    .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                            )
                            .child(
                                div()
                                    .id("rec-platform-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_scope.dispatch(&LocalPagesAction::SetRecentScope(
                                            next_scope,
                                        ));
                                    })
                                    .child(ui_svg_icon(ui_svgs::BOLT, px(13.0), muted))
                                    .child(scope_label),
                            )
                            .child(
                                div()
                                    .id("rec-filter-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(ui_svg_icon(ui_svgs::FILTER_FUNNEL, px(13.0), muted))
                                    .child("筛选器  ⌄"),
                            )
                            .child(
                                div()
                                    .w(px(230.0))
                                    .h(px(34.0))
                                    .px(px(14.0))
                                    .rounded_full()
                                    .bg(if dark {
                                        rgba(0x10141ee0)
                                    } else {
                                        rgba(0xffffffe8)
                                    })
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                                            .size(px(13.0))
                                            .color(muted),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .child("搜索最近播放的歌曲..."),
                                    ),
                            ),
                    ),
            )
            .child(body)
            .into_any_element()
    }

    fn render_analytics(&self, dark: bool) -> AnyElement {
        let a = &self.model.analytics;
        let act_clear = self.actions.clone();
        let act_go_lib = self.actions.clone();
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0xffffff08)
        } else {
            rgba(0x0f172a06)
        };

        let header = div()
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .pb(px(22.0))
            .border_b_1()
            .border_color(border_subtle)
            .child(
                div()
                    .mt(px(26.0))
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .child(
                        div()
                            .text_size(px(30.0))
                            .font_weight(FontWeight::BOLD)
                            .child("听歌统计"),
                    )
                    .child(
                        div()
                            .text_size(px(30.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x3b82f6))
                            .child("."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .child("2026"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted.opacity(0.45))
                                    .child("|"),
                            )
                            .child(div().text_size(px(12.0)).text_color(muted).child("11 / 19")),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child("记录保存在本机"),
                    )
                    .child(
                        div()
                            .id("analytics-clear")
                            .mt(px(6.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(9.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(12.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgba(0xef444466)).text_color(rgb(0xf87171)))
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_clear.dispatch(&LocalPagesAction::OpenAnalyticsClear);
                            })
                            .child("🗑  清除数据"),
                    ),
            );

        let body: AnyElement = if a.total_plays == 0 {
            let vinyl_ring_canvas = canvas(
                |bounds, _, _| bounds,
                move |bounds, _, win, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let max_r =
                        f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.48;
                    let groove_col = if dark {
                        hsla_from_rgb_u8(255, 255, 255, 0.085)
                    } else {
                        hsla_from_rgb_u8(15, 23, 42, 0.12)
                    };
                    for i in 0..9 {
                        let r = max_r * (0.44 + (i as f32) * 0.07);
                        let pts = circle_points(cx_p, cy_p, r, 64);
                        let mut pb = PathBuilder::stroke(px(1.0));
                        pb.add_polygon(&pts, true);
                        if let Ok(path) = pb.build() {
                            win.paint_path(path, groove_col);
                        }
                    }
                    let inner_pts = circle_points(cx_p, cy_p, max_r * 0.36, 48);
                    let mut fill_pb = PathBuilder::fill();
                    fill_pb.add_polygon(&inner_pts, true);
                    if let Ok(path) = fill_pb.build() {
                        win.paint_path(
                            path,
                            if dark {
                                hsla_from_rgb_u8(255, 255, 255, 0.04)
                            } else {
                                hsla_from_rgb_u8(15, 23, 42, 0.05)
                            },
                        );
                    }
                    let mut stroke_pb = PathBuilder::stroke(px(1.0));
                    stroke_pb.add_polygon(&inner_pts, true);
                    if let Ok(path) = stroke_pb.build() {
                        win.paint_path(path, groove_col);
                    }
                },
            )
            .size(px(148.0));

            div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(16.0))
                        .child(
                            div()
                                .relative()
                                .size(px(148.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(vinyl_ring_canvas)
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::NavigationSongs)
                                                .size(px(22.0))
                                                .color(if dark {
                                                    rgb(0xe2e8f0)
                                                } else {
                                                    rgb(0x334155)
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(8.0))
                                .text_size(px(26.0))
                                .font_weight(FontWeight::BOLD)
                                .child("暂无听歌记录"),
                        )
                        .child(
                            div()
                                .id("analytics-go-library")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(22.0))
                                .py(px(10.0))
                                .rounded_full()
                                .bg(if dark { rgb(0xffffff) } else { rgb(0x111827) })
                                .text_color(if dark { rgb(0x0f172a) } else { rgb(0xffffff) })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_go_lib.dispatch(&LocalPagesAction::NavigateRoute(
                                        LocalPageRoute::SongList,
                                    ));
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                        .size(px(12.0))
                                        .color(if dark { rgb(0x0f172a) } else { rgb(0xffffff) }),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child("去音乐库，听一首"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child("不需要打卡，也没有目标。只管享受音乐。"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .text_size(px(10.5))
                        .text_color(muted.opacity(0.75))
                        .child("汇总本机各音源的聆听记录 · 每日时长保留 730 天，曲目记录最多 10,000 首。")
                        .child("累计榜单不随时长范围变化；记录可能因保留策略而不完整。"),
                )
                .into_any_element()
        } else {
            let max_artist_plays =
                a.top_artists.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;
            let mut bars = div().flex().flex_col().gap(px(10.0));
            for (artist, count) in a.top_artists.iter().take(8) {
                let ratio = (*count as f32 / max_artist_plays).clamp(0.05, 1.0);
                bars = bars.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(div().w(px(160.0)).text_size(px(12.5)).child(artist.clone()))
                        .child(
                            div().flex_1().h(px(10.0)).rounded_full().bg(card_bg).child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(rgb(0x3b82f6)),
                            ),
                        )
                        .child(
                            div()
                                .w(px(56.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(format!("{count} 次")),
                        ),
                );
            }
            let metric = |label: &'static str, value: String| {
                div()
                    .flex_1()
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(px(11.5)).text_color(muted).child(label))
                    .child(
                        div()
                            .text_size(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .child(value),
                    )
            };
            div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(14.0))
                        .child(metric("累计播放", format!("{} 次", a.total_plays)))
                        .child(metric("聆听时长", format!("{} 分钟", a.total_minutes)))
                        .child(metric("收听曲目", format!("{} 首", a.distinct_tracks)))
                        .child(metric("连续天数", format!("{} 天", a.streak_days))),
                )
                .child(
                    div()
                        .p(px(20.0))
                        .rounded(px(14.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .child("最常收听艺术家"),
                        )
                        .child(bars),
                )
                .into_any_element()
        };

        div()
            .id("lp-analytics-scroll")
            .flex()
            .flex_col()
            .gap(px(18.0))
            .size_full()
            .max_w(px(1160.0))
            .mx_auto()
            .px(px(48.0))
            .pt(px(22.0))
            .pb(px(112.0))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

impl Render for LocalPagesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.model.theme_mode == ThemeMode::Dark;
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x111827) };
        let content = match self.model.route {
            LocalPageRoute::Home => self.render_home(dark),
            LocalPageRoute::SongList => self.render_song_list(dark, window, cx),
            LocalPageRoute::Playlists => self.render_playlists(dark),
            LocalPageRoute::RecentPlayback => self.render_recent(dark),
            LocalPageRoute::ListeningAnalytics => self.render_analytics(dark),
        };
        div().size_full().text_color(ink).child(content)
    }
}
