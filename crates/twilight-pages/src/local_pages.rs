//! Theme-adaptive Home variants, 100k virtualized SongList & detail views, Playlists, Recent, and Analytics.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, Render, SharedString, UniformListScrollHandle,
    Window, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use twilight_core::{HomePageMode, RecentScope};
use twilight_theme::ThemeMode;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, CoverImg, ExplicitBadge, SearchField,
    VirtualGrid, VirtualTable, compute_virtual_table_range, estimate_grid_columns,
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
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LocalPagesAction {
    NavigateRoute(LocalPageRoute),
    SetSearchQuery(String),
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
        let (heading, subtitle) = match variant {
            HomeVariant::LocalHome => (
                "Local Music Home",
                format!(
                    "{} tracks · {} albums indexed",
                    self.model.total_library_tracks,
                    self.model.albums.len()
                ),
            ),
            HomeVariant::OnlineHome => (
                "Online Streaming Discovery",
                "Empty local library fallback or Streaming home mode".to_string(),
            ),
            HomeVariant::ArchiveHome => (
                "Aurora Archive — Record Living Room",
                format!("{} curated records", self.model.albums.len()),
            ),
            HomeVariant::NightHarborHome => (
                "Obsidian Night Harbor Console",
                "Floating glass telemetry & precision queue jump".to_string(),
            ),
            HomeVariant::SoundFieldHome => (
                "Paper Sound Field",
                "Editorial spatial album showcase".to_string(),
            ),
        };

        let card_bg = if dark {
            rgba(0xffffff0f)
        } else {
            rgba(0x0f172a09)
        };
        let act_songs = self.actions.clone();
        let act_recent = self.actions.clone();
        let act_import = self.actions.clone();

        let mut album_row = div().flex().flex_row().flex_wrap().gap(px(16.0));
        for album in self.model.albums.iter().take(6) {
            let aid = album.id.clone();
            let act_alb = self.actions.clone();
            album_row = album_row.child(
                div()
                    .id(SharedString::from(format!("home-album-{}", album.id)))
                    .w(px(172.0))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(card_bg)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act_alb.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                    })
                    .child(CoverImg::new(album.cover_url.clone(), px(148.0), px(10.0)))
                    .child(
                        div()
                            .mt(px(8.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(album.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x94a3b8))
                            .child(album.artist.clone()),
                    ),
            );
        }

        div()
            .id("lp-home-scroll")
            .flex()
            .flex_col()
            .gap(px(20.0))
            .size_full()
            .overflow_y_scroll()
            .p(px(28.0))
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
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(rgb(0x94a3b8))
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new("home-all-songs", "All Songs")
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_songs.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                    }),
                            )
                            .child(
                                BohrButton::new("home-recent", "Recent")
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_recent.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::RecentPlayback,
                                        ));
                                    }),
                            )
                            .child(
                                BohrButton::new("home-import", "Folders")
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                                    }),
                            ),
                    ),
            )
            .child(album_row)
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
        let row_bg_sel = rgb(0x7c4dff).opacity(0.18);
        let row_hover = if dark {
            rgba(0xffffff0e)
        } else {
            rgba(0x0f172a0c)
        };
        let tracks = self.model.tracks.clone();
        let selected_ranges = self.selection.selected_ranges.clone();
        let actions_row = self.actions.clone();
        let act_search = self.actions.clone();
        let act_play_all = self.actions.clone();
        let act_shuffle = self.actions.clone();
        let act_mode_tbl = self.actions.clone();
        let act_mode_grid = self.actions.clone();

        let filtered: Vec<(usize, LibraryTrackItem)> = tracks
            .into_iter()
            .enumerate()
            .filter(|(_, t)| {
                self.model.search_query.trim().is_empty()
                    || t.title
                        .to_lowercase()
                        .contains(&self.model.search_query.to_lowercase())
                    || t.artist
                        .to_lowercase()
                        .contains(&self.model.search_query.to_lowercase())
            })
            .collect();

        let _vis_range = compute_virtual_table_range(
            filtered.len(),
            0.0,
            600.0,
            0.0,
            SONG_LIST_ROW_HEIGHT_PX as f32,
            SONG_LIST_OVERSCAN_ROWS,
        );

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new("sl-play-all", "Play All")
                            .size(BohrButtonSize::Md)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_ev, _w, _cx| {
                                act_play_all.dispatch(&LocalPagesAction::PlayAllTracks);
                            }),
                    )
                    .child(
                        BohrButton::new("sl-shuffle", "Shuffle")
                            .size(BohrButtonSize::Md)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_ev, _w, _cx| {
                                act_shuffle.dispatch(&LocalPagesAction::ShuffleAllTracks);
                            }),
                    )
                    .child(
                        BohrButton::new("sl-view-tbl", "Table")
                            .size(BohrButtonSize::Sm)
                            .variant(
                                if self.model.song_display_mode == SongListDisplayMode::Table {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Ghost
                                },
                            )
                            .on_click(move |_ev, _w, _cx| {
                                act_mode_tbl.dispatch(&LocalPagesAction::SetDisplayMode(
                                    SongListDisplayMode::Table,
                                ));
                            }),
                    )
                    .child(
                        BohrButton::new("sl-view-grid", "Albums")
                            .size(BohrButtonSize::Sm)
                            .variant(
                                if self.model.song_display_mode == SongListDisplayMode::AlbumGrid {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Ghost
                                },
                            )
                            .on_click(move |_ev, _w, _cx| {
                                act_mode_grid.dispatch(&LocalPagesAction::SetDisplayMode(
                                    SongListDisplayMode::AlbumGrid,
                                ));
                            }),
                    ),
            )
            .child(
                SearchField::new("sl-search", self.model.search_query.clone())
                    .track_focus(search_focus)
                    .on_change(move |q, _w, _cx| {
                        act_search.dispatch(&LocalPagesAction::SetSearchQuery(q));
                    }),
            );

        let body: AnyElement = match self.model.song_display_mode {
            SongListDisplayMode::Table => {
                let items_arc = Arc::new(filtered);
                let ranges_arc = Arc::new(selected_ranges);
                VirtualTable::new(
                    "sl-virtual-table",
                    items_arc.len(),
                    move |range, _w, _cx| {
                        range
                            .filter_map(|idx| items_arc.get(idx).map(|pair| (idx, pair)))
                            .map(|(idx, (orig_idx, track))| {
                                let is_sel = ranges_arc
                                    .iter()
                                    .any(|&(s, e)| *orig_idx >= s && *orig_idx < e);
                                let tid = track.id.clone();
                                let act = actions_row.clone();
                                let mut row = div()
                                    .id(SharedString::from(format!("sl-row-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(SONG_LIST_ROW_HEIGHT_PX as f32))
                                    .w_full()
                                    .px(px(14.0))
                                    .gap(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(if is_sel { row_bg_sel } else { rgba(0x00000000) })
                                    .hover(move |s| s.bg(row_hover))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                                    })
                                    .child(CoverImg::new(
                                        track.cover_url.clone(),
                                        px(38.0),
                                        px(6.0),
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(track.title.clone()),
                                                    )
                                                    .when(track.explicit, |d| {
                                                        d.child(ExplicitBadge)
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(rgb(0x94a3b8))
                                                    .child(format!(
                                                        "{} · {}",
                                                        track.artist, track.album
                                                    )),
                                            ),
                                    );
                                row = row.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(0x94a3b8))
                                        .child(format_mm_ss(track.duration_sec)),
                                );
                                row
                            })
                            .collect()
                    },
                )
                .scroll_handle(self.table_scroll.clone())
                .into_any_element()
            }
            SongListDisplayMode::AlbumGrid | SongListDisplayMode::ArtistGrid => {
                let cols = estimate_grid_columns(
                    self.model.viewport_width_px,
                    self.model.viewport_width_px,
                );
                let albums_arc = Arc::new(self.model.albums.clone());
                let act_alb = self.actions.clone();
                VirtualGrid::new(
                    "sl-virtual-grid",
                    albums_arc.len(),
                    cols,
                    move |idx, _w, _cx| {
                        let alb = &albums_arc[idx];
                        let aid = alb.id.clone();
                        let act = act_alb.clone();
                        div()
                            .id(SharedString::from(format!("sl-grid-card-{idx}")))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(10.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0d))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                            })
                            .child(CoverImg::new(alb.cover_url.clone(), px(140.0), px(10.0)))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(alb.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(0x94a3b8))
                                    .child(alb.artist.clone()),
                            )
                    },
                )
                .scroll_handle(self.grid_scroll.clone())
                .into_any_element()
            }
        };

        let mut detail_strip = div().flex().flex_row().flex_wrap().gap(px(6.0));
        let sections = [
            ("Tracks", LibraryDetailSection::Tracks),
            ("Album", LibraryDetailSection::AlbumDetail),
            ("Artist", LibraryDetailSection::ArtistDetail),
            ("Identity", LibraryDetailSection::ArtistIdentity),
            ("Genres", LibraryDetailSection::GenreBrowse),
            ("Workspace", LibraryDetailSection::GenreWorkspace),
            ("Focus", LibraryDetailSection::MusicFocus),
            ("Explore", LibraryDetailSection::MusicExploration),
            ("Tags", LibraryDetailSection::MusicTags),
            ("Ratings", LibraryDetailSection::PersonalRatings),
            ("Preferences", LibraryDetailSection::PersonalPreferences),
            ("Versions", LibraryDetailSection::MusicVersions),
        ];
        for (label, sec) in sections {
            let act_sec = self.actions.clone();
            detail_strip = detail_strip.child(
                BohrButton::new(format!("sl-sec-{label}"), label)
                    .size(BohrButtonSize::Sm)
                    .variant(if self.model.detail_section == sec {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .on_click(move |_ev, _w, _cx| {
                        act_sec.dispatch(&LocalPagesAction::SetDetailSection(sec));
                    }),
            );
        }

        let mut panel_detail: Option<AnyElement> = None;
        match self.model.detail_section {
            LibraryDetailSection::AlbumDetail => {
                if let Some(alb) = &self.model.selected_album {
                    panel_detail = Some(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(16.0))
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(CoverImg::new(alb.cover_url.clone(), px(92.0), px(10.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(18.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child(alb.title.clone()),
                                    )
                                    .child(
                                        div().text_size(px(13.0)).text_color(rgb(0x94a3b8)).child(
                                            format!(
                                                "{} · {} · {} tracks",
                                                alb.artist,
                                                alb.release_date
                                                    .as_deref()
                                                    .unwrap_or("Unknown Date"),
                                                alb.track_count
                                            ),
                                        ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
            LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                if let Some(art) = &self.model.selected_artist {
                    panel_detail = Some(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(format!(
                                "{} (Aliases: {}) — {} tracks / {} albums",
                                art.name,
                                art.aliases.join(", "),
                                art.track_count,
                                art.album_count
                            ))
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
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff0a))
                        .child(format!(
                            "Focus Rules Active: {} (Selection Lease: {} rows selected)",
                            self.model.focus_rules.len(),
                            self.selection.selected_count()
                        ))
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicExploration => {
                panel_detail = Some(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff0a))
                        .child(format!(
                            "Exploration Shelves: {}",
                            self.model.exploration_shelves.len()
                        ))
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicTags => {
                panel_detail = Some(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff0a))
                        .child(format!("Indexed Tags: {}", self.model.tags.len()))
                        .into_any_element(),
                );
            }
            LibraryDetailSection::PersonalRatings | LibraryDetailSection::PersonalPreferences => {
                panel_detail = Some(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff0a))
                        .child("Personal Ratings & Preferences Filter Active")
                        .into_any_element(),
                );
            }
            LibraryDetailSection::MusicVersions => {
                panel_detail = Some(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff0a))
                        .child("Alternate Versions & Remasters Matrix")
                        .into_any_element(),
                );
            }
            LibraryDetailSection::Tracks => {}
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .size_full()
            .p(px(24.0))
            .child(header)
            .child(detail_strip)
            .when_some(panel_detail, |this, el| this.child(el))
            .child(div().flex_1().min_h(px(0.0)).child(body))
            .into_any_element()
    }

    fn render_playlists(&self) -> AnyElement {
        let act_new = self.actions.clone();
        let act_agg = self.actions.clone();
        let mut grid = div().flex().flex_row().flex_wrap().gap(px(16.0));
        for p in &self.model.playlists {
            let pid = p.id.clone();
            let act_open = self.actions.clone();
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("pl-card-{}", p.id)))
                    .w(px(200.0))
                    .p(px(14.0))
                    .rounded(px(14.0))
                    .bg(rgba(0xffffff0d))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act_open.dispatch(&LocalPagesAction::OpenPlaylist(pid.clone()));
                    })
                    .child(CoverImg::new(p.cover_url.clone(), px(172.0), px(10.0)))
                    .child(
                        div()
                            .mt(px(8.0))
                            .font_weight(FontWeight::BOLD)
                            .child(p.title.clone()),
                    )
                    .child(div().text_size(px(11.0)).text_color(rgb(0x94a3b8)).child(
                        if p.is_aggregate {
                            format!("Smart · {} tracks", p.track_count)
                        } else {
                            format!("{} tracks", p.track_count)
                        },
                    )),
            );
        }

        div()
            .id("lp-playlists-scroll")
            .flex()
            .flex_col()
            .gap(px(16.0))
            .size_full()
            .overflow_y_scroll()
            .p(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .child("Playlists"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new("pl-new-btn", "New Playlist")
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_new.dispatch(&LocalPagesAction::CreatePlaylist {
                                            aggregate: false,
                                        });
                                    }),
                            )
                            .child(
                                BohrButton::new("pl-new-agg-btn", "New Smart Playlist")
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_agg.dispatch(&LocalPagesAction::CreatePlaylist {
                                            aggregate: true,
                                        });
                                    }),
                            ),
                    ),
            )
            .child(grid)
            .into_any_element()
    }

    fn render_recent(&self) -> AnyElement {
        let scopes = [
            ("This Device", RecentScope::Device),
            ("All Devices", RecentScope::All),
        ];
        let mut scope_row = div().flex().flex_row().gap(px(8.0));
        for (label, sc) in scopes {
            let act = self.actions.clone();
            scope_row = scope_row.child(
                BohrButton::new(format!("rec-scope-{label}"), label)
                    .size(BohrButtonSize::Sm)
                    .variant(if self.model.recent_scope == sc {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_ev, _w, _cx| {
                        act.dispatch(&LocalPagesAction::SetRecentScope(sc));
                    }),
            );
        }

        let mut list = div().flex().flex_col().gap(px(6.0));
        for t in self.model.recent_tracks.iter().take(50) {
            let tid = t.id.clone();
            let act = self.actions.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("rec-row-{}", t.id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(rgba(0xffffff0a))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                    })
                    .child(format!("{} — {}", t.title, t.artist))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x94a3b8))
                            .child(format_mm_ss(t.duration_sec)),
                    ),
            );
        }

        div()
            .id("lp-recent-scroll")
            .flex()
            .flex_col()
            .gap(px(14.0))
            .size_full()
            .overflow_y_scroll()
            .p(px(24.0))
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::BOLD)
                    .child("Recent Playback"),
            )
            .child(scope_row)
            .child(list)
            .into_any_element()
    }

    fn render_analytics(&self) -> AnyElement {
        let a = &self.model.analytics;
        let act_clear = self.actions.clone();
        let max_artist_plays = a.top_artists.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;

        let mut bars = div().flex().flex_col().gap(px(8.0));
        for (artist, count) in a.top_artists.iter().take(8) {
            let ratio = (*count as f32 / max_artist_plays).clamp(0.05, 1.0);
            bars = bars.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().w(px(150.0)).text_size(px(12.0)).child(artist.clone()))
                    .child(
                        div()
                            .flex_1()
                            .h(px(10.0))
                            .rounded_full()
                            .bg(rgba(0xffffff14))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(rgb(0xa885f7)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(48.0))
                            .text_size(px(11.0))
                            .text_color(rgb(0x94a3b8))
                            .child(format!("{count}")),
                    ),
            );
        }

        div()
            .id("lp-analytics-scroll")
            .flex()
            .flex_col()
            .gap(px(18.0))
            .size_full()
            .overflow_y_scroll()
            .p(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .child("Listening Analytics"),
                    )
                    .child(
                        BohrButton::new("analytics-clear", "Clear Stats")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Danger)
                            .on_click(move |_ev, _w, _cx| {
                                act_clear.dispatch(&LocalPagesAction::OpenAnalyticsClear);
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(format!("Plays: {}", a.total_plays)),
                    )
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(format!("Minutes: {}", a.total_minutes)),
                    )
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(format!("Tracks: {}", a.distinct_tracks)),
                    )
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff0c))
                            .child(format!("Streak: {}d", a.streak_days)),
                    ),
            )
            .child(bars)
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
            LocalPageRoute::Playlists => self.render_playlists(),
            LocalPageRoute::RecentPlayback => self.render_recent(),
            LocalPageRoute::ListeningAnalytics => self.render_analytics(),
        };
        div().size_full().text_color(ink).child(content)
    }
}
