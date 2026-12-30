use gpui::Window;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use twilight_core::{
    HomePageMode, ListeningAnalyticsSummary, ListeningDayTotal, PlaybackOrderMode, RecentScope,
};
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::ThemeMode;
use twilight_ui::{UiLocale, l};

pub const SONG_LIST_ROW_HEIGHT_PX: f64 = 56.0;
pub const SONG_LIST_OVERSCAN_ROWS: usize = 8;

/// Library duration uses the full database sum in seconds, separately from listening history.
pub fn format_library_duration(seconds: f64) -> String {
    format_library_duration_for(seconds, UiLocale::ZhCn)
}

pub fn format_library_duration_for(seconds: f64, locale: UiLocale) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    if seconds >= 86_400.0 {
        format!(
            "{:.1} {}",
            seconds / 86_400.0,
            l(locale, "天", "days")
        )
    } else if seconds >= 3_600.0 {
        format!(
            "{:.1} {}",
            seconds / 3_600.0,
            l(locale, "小时", "hrs")
        )
    } else {
        format!(
            "{:.0} {}",
            (seconds / 60.0).round(),
            l(locale, "分钟", "min")
        )
    }
}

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
    PlaylistDetail,
    ArtistIdentity,
    GenreBrowse,
    GenreWorkspace,
    MusicFocus,
    MusicExploration,
    MusicTags,
    PersonalRatings,
    PersonalPreferences,
    MusicVersions,
    LibraryMaintenance,
}

/// Lightweight track row DTO supporting 100k+ virtualized tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LibraryTrackItem {
    /// Only populated for physical local tracks. The key opens the same profile as the artist grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_artist_links: Vec<(String, String)>,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: f64,
    pub cover_url: Option<String>,
    pub explicit: bool,
    /// Legacy whole-star summary retained for existing callers.
    pub rating: u8,
    /// Exact personal rating: 1–10 half-star steps, or no current rating.
    #[serde(default)]
    pub rating_steps: Option<u8>,
    pub format_badge: String,
    pub version_label: Option<String>,
    #[serde(default)]
    pub metadata_match_label: Option<String>,
    #[serde(default)]
    pub sample_rate_hz: Option<i64>,
    #[serde(default)]
    pub bit_depth: Option<i64>,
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
    #[serde(default)]
    pub compilation: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetailFacts {
    pub duration_sec: f64,
    pub formats: Vec<String>,
    #[serde(default)]
    pub quality_label: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub genre_separators: String,
}

impl AlbumSummaryItem {
    pub fn type_text(&self, locale: UiLocale) -> &'static str {
        if self.compilation { l(locale, "合辑", "Compilation") }
        else if (1..=3).contains(&self.track_count) { l(locale, "单曲 / EP", "Single / EP") }
        else { l(locale, "专辑", "Album") }
    }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionGridModel {
    pub kind: twilight_core::twilight_db::collection_view::Kind,
    pub state: twilight_core::twilight_db::collection_view::State,
    pub search: String,
    pub albums: Vec<AlbumSummaryItem>,
    pub artists: Vec<ArtistProfileModel>,
    pub genres: Vec<String>,
    pub loading: bool,
    pub error: Option<String>,
    /// First row for each A–Z letter in this projection's display order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_offsets: Option<[Option<usize>; 26]>,
    #[serde(skip)]
    pub artwork: std::collections::BTreeMap<String, twilight_core::hub::CollectionCover>,
    #[serde(skip)]
    pub artwork_token: Option<twilight_core::twilight_db::album_browse::Token>,
}

/// Genre item rendered inside `GenreBrowse` / `GenreWorkspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenreSummaryItem {
    pub name: String,
    pub track_count: usize,
    pub album_count: usize,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GenreSort {
    #[default]
    #[serde(rename = "trackCount-desc")]
    Count,
    #[serde(rename = "name-asc")]
    NameAsc,
    #[serde(rename = "name-desc")]
    NameDesc,
    #[serde(rename = "added-newest")]
    AddedNewest,
}

impl GenreSort {
    pub const ALL: [Self; 4] = [Self::Count, Self::NameAsc, Self::NameDesc, Self::AddedNewest];

    pub fn key(self) -> &'static str {
        match self {
            Self::Count => "trackCount-desc",
            Self::NameAsc => "name-asc",
            Self::NameDesc => "name-desc",
            Self::AddedNewest => "added-newest",
        }
    }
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
    #[serde(default)] pub pinned: bool,
    pub rule_summary: Option<String>,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub external_source_label: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnalyticsRankingsTab {
    #[default]
    Tracks,
    Artists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnalyticsRankingsSort {
    #[default]
    Seconds,
    Plays,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsTrackItem {
    pub stat_key: String,
    pub resolved_track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
    pub seconds: f64,
    pub plays: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsArtistItem {
    pub id: String,
    pub name: String,
    pub local_artist_key: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
    pub cover_url: Option<String>,
    pub track_count: usize,
    pub plays: i64,
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsFormatItem {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsV2Model {
    pub utc_year: i32,
    pub utc_month: u32,
    pub utc_day: u32,
    pub today_key: String,
    pub total_seconds: f64,
    pub total_plays: u64,
    pub distinct_tracks: usize,
    pub favorite_track: Option<AnalyticsTrackItem>,
    pub formats: Vec<AnalyticsFormatItem>,
    pub rhythm_range_days: u32,
    pub rhythm_summary: Option<ListeningAnalyticsSummary>,
    #[serde(default)]
    pub rhythm_hourly: Vec<f64>,
    #[serde(default)]
    pub rhythm_weekday: Vec<f64>,
    pub footprint_days: Vec<ListeningDayTotal>,
    pub footprint_active_days: u32,
    pub footprint_longest_streak: u32,
    pub footprint_best_day: Option<ListeningDayTotal>,
    pub rankings_tab: AnalyticsRankingsTab,
    pub rankings_sort: AnalyticsRankingsSort,
    pub ranked_tracks: Vec<AnalyticsTrackItem>,
    pub ranked_artists: Vec<AnalyticsArtistItem>,
    pub clear_notice: Option<String>,
}

impl Default for AnalyticsV2Model {
    fn default() -> Self {
        Self {
            utc_year: 0,
            utc_month: 0,
            utc_day: 0,
            today_key: String::new(),
            total_seconds: 0.0,
            total_plays: 0,
            distinct_tracks: 0,
            favorite_track: None,
            formats: Vec::new(),
            rhythm_range_days: 30,
            rhythm_summary: None,
            rhythm_hourly: vec![0.0; 24],
            rhythm_weekday: vec![0.0; 7],
            footprint_days: Vec::new(),
            footprint_active_days: 0,
            footprint_longest_streak: 0,
            footprint_best_day: None,
            rankings_tab: AnalyticsRankingsTab::Tracks,
            rankings_sort: AnalyticsRankingsSort::Seconds,
            ranked_tracks: Vec::new(),
            ranked_artists: Vec::new(),
            clear_notice: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalyticsAction {
    SetRhythmRange(u32),
    SetRankingsTab(AnalyticsRankingsTab),
    SetRankingsSort(AnalyticsRankingsSort),
    PlayTrack(String),
    PlayRanking,
    OpenArtist(String),
    OpenProviderArtist(String, String),
    Refresh,
}

pub use super::focus::{CurationAction, CurationModel};
pub use super::maintenance::{MaintenanceAction, MaintenanceModel};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomePlaybackSnapshot {
    pub is_playing: bool,
    pub is_favorite: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub volume: f64,
    pub muted: bool,
    pub play_mode: PlaybackOrderMode,
    pub codec: String,
    pub sample_rate_hz: Option<i64>,
    pub bit_depth: Option<i64>,
    pub queue_total: usize,
}

impl Default for HomePlaybackSnapshot {
    fn default() -> Self {
        Self {
            is_playing: false,
            is_favorite: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            volume: 0.7,
            muted: false,
            play_mode: PlaybackOrderMode::Sequential,
            codec: String::new(),
            sample_rate_hz: None,
            bit_depth: None,
            queue_total: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NcmToplistCard {
    pub id: String,
    pub name: String,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub cover_origin: Option<String>,
    pub update_frequency: String,
    pub track_count: usize,
    pub tracks_preview: Vec<(String, String)>,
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
    pub managing: bool,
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
            managing:false,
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
            self.managing=false;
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

    pub fn invert(&mut self) {
        let mut start=0;
        let mut result=Vec::new();
        for &(a,b) in &self.selected_ranges {
            if start<a {result.push((start,a));}
            start=b;
        }
        if start<self.total_items { result.push((start,self.total_items)); }
        self.lease_id+=1;
        self.selected_ranges=result;
        self.anchor_index=None;
    }

    pub fn clear(&mut self) {
        self.managing=false;
        self.selected_ranges.clear();
        self.anchor_index = None;
        self.lease_id += 1;
    }

    pub fn clear_if_lease(&mut self, lease_id: u64) {
        if self.lease_id == lease_id {
            self.clear();
        }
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

    pub fn add_range(&mut self, anchor: usize, index: usize) {
        if index >= self.total_items || anchor >= self.total_items { return; }
        self.selected_ranges.push((anchor.min(index), anchor.max(index) + 1));
        self.merge_ranges();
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

#[derive(Debug,Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct HomeRank{pub key:String,pub track_id:Option<String>,pub remote:bool,pub title:String,pub artist:String,pub cover:Option<String>,pub seconds:f64,pub plays:i64}
#[derive(Debug,Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct HomeShelves{#[serde(default)] pub error:Option<String>,pub library_revision:i64,pub statistics_revision:i64,pub rank:Vec<HomeRank>,pub albums:Vec<AlbumSummaryItem>,pub days:std::collections::BTreeMap<String,f64>,pub recorded:bool}
/// Unified decoupled state model driving Home, SongList, Playlists, Recent, and Analytics pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalPagesViewModel {
    #[serde(default)] pub collection_grid: Option<CollectionGridModel>,
    pub theme_mode: ThemeMode,
    pub preset_id: BuiltInThemePresetId,
    pub home_page_mode: HomePageMode,
    #[serde(default)] pub home_shelves: HomeShelves,
    pub route: LocalPageRoute,
    pub viewport_width_px: f32,
    #[serde(default)]
    pub catalog_removed_count:usize,
    /// The most recent completed library action on this SongList page.
    #[serde(default)]
    pub catalog_notice:String,
    pub total_library_tracks: usize,
    #[serde(default)]
    pub total_library_duration_sec: f64,
    pub content_revision: u64,
    pub history_revision: u64,
    pub search_query: String,
    pub song_display_mode: SongListDisplayMode,
    pub detail_section: LibraryDetailSection,
    pub recent_scope: RecentScope,
    pub active_genre: Option<String>,
    #[serde(default)]
    pub genre_sort: GenreSort,
    #[serde(default)]
    /// Recently added tracks in playback catalog order. A missing cover still
    /// occupies a distinct track slot in the Genre mosaic's fallback pool.
    pub genre_cover_pool: Vec<Option<String>>,
    pub selected_album: Option<AlbumSummaryItem>,
    #[serde(default)]
    pub album_view: twilight_core::twilight_db::album_view::AlbumViewState,
    #[serde(default="twilight_core::twilight_db::album_view::AlbumViewState::catalog_default")]
    pub catalog_view: twilight_core::twilight_db::album_view::AlbumViewState,
    #[serde(default="twilight_core::twilight_db::album_view::AlbumViewState::playlist_default")]
    pub manual_view: twilight_core::twilight_db::album_view::AlbumViewState,
    #[serde(default)]
    pub album_all_favorited: Option<bool>,
    #[serde(default)]
    pub album_action_pending: bool,
    #[serde(default)]
    pub album_action_message: Option<String>,
    #[serde(default)]
    pub album_action_error: bool,
    #[serde(default)]
    pub album_detail_facts: Option<AlbumDetailFacts>,
    #[serde(default)]
    pub album_rating: Option<crate::album_rating::AlbumRatingModel>,
    #[serde(default)]
    pub album_metadata: Option<crate::album_rating::AlbumPreview>,
    #[serde(default)]
    pub album_metadata_error: Option<String>,
    pub selected_artist: Option<ArtistProfileModel>,
    #[serde(default)]
    pub artist_identity: crate::artist_identity::ArtistIdentityModel,
    #[serde(default)]
    pub selected_playlist: Option<PlaylistCardItem>,
    #[serde(default)]
    pub playlist_playback_pending: bool,
    #[serde(default)]
    pub playlist_search_query: String,
    #[serde(default)]
    pub playlist_migration_conflicts: usize,
    #[serde(default)]
    pub playlist_migration_replacements: usize,
    #[serde(default)]
    pub playlist_migration_error: Option<String>,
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
    #[serde(default)]
    pub added_tracks: Vec<LibraryTrackItem>,
    pub analytics: ListeningAnalyticsModel,
    #[serde(default)]
    pub analytics_v2: AnalyticsV2Model,
    #[serde(default)]
    pub curation: CurationModel,
    #[serde(default)]
    pub maintenance: MaintenanceModel,
    #[serde(default)]
    pub playback: HomePlaybackSnapshot,
    #[serde(default)]
    pub ncm_toplists: Vec<NcmToplistCard>,
    #[serde(default)]
    pub ncm_toplists_loading: bool,
    #[serde(default)]
    pub active_track_id: Option<String>,
    /// Current queue metadata is independent of the bounded library previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_track: Option<LibraryTrackItem>,
    #[serde(default)]
    pub online_search_enabled: bool,
    #[serde(default)]
    pub sort_label: String,
}

impl LocalPagesViewModel {
    /// Home and the library stage follow the queue, even outside the visible search results.
    pub fn featured_track(&self) -> Option<&LibraryTrackItem> {
        if let Some(id) = self.active_track_id.as_deref() {
            // Preview-only models can still resolve the ID, but never show a different song.
            return self.active_track.as_ref().filter(|t| t.id == id).or_else(|| {
                self.tracks.iter().chain(&self.recent_tracks).chain(&self.added_tracks)
                    .find(|t| t.id == id)
            });
        }
        self.recent_tracks.first().or_else(|| self.added_tracks.first()).or_else(|| self.tracks.first())
    }
}

impl Default for LocalPagesViewModel {
    fn default() -> Self {
        Self {
            collection_grid: None,
            theme_mode: ThemeMode::Dark,
            preset_id: BuiltInThemePresetId::TwilightEchoDefault,
            home_page_mode: HomePageMode::Auto, home_shelves:Default::default(),
            route: LocalPageRoute::Home,
            viewport_width_px: 1200.0,
            catalog_removed_count:0,
            catalog_notice:String::new(),
            total_library_tracks: 0,
            total_library_duration_sec: 0.0,
            content_revision: 1,
            history_revision: 1,
            search_query: String::new(),
            song_display_mode: SongListDisplayMode::Table,
            detail_section: LibraryDetailSection::Tracks,
            recent_scope: RecentScope::Device,
            active_genre: None,
            genre_sort: GenreSort::default(),
            genre_cover_pool: Vec::new(),
            selected_album: None,
            album_view: Default::default(),
            catalog_view: twilight_core::twilight_db::album_view::AlbumViewState::catalog_default(),
            manual_view: twilight_core::twilight_db::album_view::AlbumViewState::playlist_default(),
            album_all_favorited: None,
            album_action_pending: false,
            album_action_message: None,
            album_action_error: false,
            album_detail_facts: None,
            album_rating: None,
            album_metadata: None,
            album_metadata_error: None,
            selected_artist: None,
            artist_identity: Default::default(),
            selected_playlist: None,
            playlist_playback_pending: false,
            playlist_search_query: String::new(),
            playlist_migration_conflicts: 0,
            playlist_migration_replacements: 0,
            playlist_migration_error: None,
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
            added_tracks: Vec::new(),
            analytics: ListeningAnalyticsModel::default(),
            analytics_v2: AnalyticsV2Model::default(),
            curation: CurationModel::default(),
            maintenance: MaintenanceModel::default(),
            playback: HomePlaybackSnapshot::default(),
            ncm_toplists: Vec::new(),
            ncm_toplists_loading: false,
            active_track_id: None,
            active_track: None,
            online_search_enabled: false,
            sort_label: "名称 A-Z".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AlbumViewChange {
    Reset,
    Sort(twilight_core::twilight_db::album_view::AlbumSort),
    Direction(twilight_core::twilight_db::library::SortDirection),
    Lossless(bool),
    Dsd(bool),
    Rate(String),
    Depth(String),
    Folder(String),
    Provider(String),
}
impl AlbumViewChange {
    pub fn apply(
        self,
        state: &mut twilight_core::twilight_db::album_view::AlbumViewState,
    ) -> Result<(), String> {
        self.apply_for(state, UiLocale::ZhCn)
    }

    pub fn apply_for(
        self,
        state: &mut twilight_core::twilight_db::album_view::AlbumViewState,
        locale: UiLocale,
    ) -> Result<(), String> {
        let number = |v: String| -> Result<Option<i64>, String> {
            if v.trim().is_empty() {
                Ok(None)
            } else {
                v.trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(Some)
                    .ok_or_else(|| {
                        l(
                            locale,
                            "请输入正整数，或清空以显示全部",
                            "Enter a positive integer, or clear to show all",
                        )
                        .into()
                    })
            }
        };
        let text = |v: String| (!v.trim().is_empty()).then(|| v.trim().to_owned());
        match self {
            Self::Reset => *state = Default::default(),
            Self::Sort(k) => state.sort_key = k,
            Self::Direction(d) => state.sort_direction = d,
            Self::Lossless(v) => state.filters.lossless = v,
            Self::Dsd(v) => state.filters.dsd = v,
            Self::Rate(v) => state.filters.sample_rate = number(v)?,
            Self::Depth(v) => state.filters.bit_depth = number(v)?,
            Self::Folder(v) => state.filters.folder = text(v),
            Self::Provider(v) => state.filters.provider = text(v),
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum LocalPagesAction {
    HomeShelfRoute(&'static str),
    HomeShelfQueue{album:Option<String>,track:Option<String>,revision:i64},

    ShelfPin { id:String, pinned:bool },
    ShelfMove { from:String, to:String },
    PlayAggregateAll,
    EditAggregate(twilight_core::twilight_db::aggregate_view::AggregateEdit),
    AlbumRating(crate::album_rating::AlbumRatingAction),
    SetAlbumView(String, AlbumViewChange),
    SetCatalogView(AlbumViewChange),
    SetManualView(AlbumViewChange),
    ReorderManualDrag { generation:u64, source:usize, target:usize, ranges:Vec<(usize,usize)> },
    FavoriteAlbumTracks,
    CreateAlbumPlaylist,
    OpenAlbumVersions,
    OpenTrackContext {
        track_id: String,
        row_index: Option<usize>,
        x: f32,
        y: f32,
    },
    ContextCommand(String),
    DismissContext,
    ReportError(String),
    RefreshStaleRows,
    NavigateRoute(LocalPageRoute),
    SetSearchQuery(String),
    ToggleOnlineSearch,
    CycleSortOrder,
    SetCollectionSort(twilight_core::twilight_db::collection_view::Sort),
    SetCollectionGenre(String),
    RefreshLibrary,
    SetDisplayMode(SongListDisplayMode),
    SetDetailSection(LibraryDetailSection),
    SetRecentScope(RecentScope),
    PlayAllTracks,
    ShuffleAllTracks,
    PlayTrack(String),
    SelectWholeCatalog,
    CatalogRow { id: String, index: usize, gesture: super::catalog_table::Gesture },
    TrackClick {
        track_id: String,
        row_index: Option<usize>,
        count: usize,
        control: bool,
        shift: bool,
    },
    OpenAlbum(String),
    OpenArtist(String),
    OpenArtistByName(String),
    ArtistIdentityPage(usize),
    SelectArtistIdentity(String),
    ArtistIdentityReview(u64, crate::album_rating::ReleaseIntent),
    UseArtistProfile {id:String,target:Option<String>,reset:bool},
    ArtistIdentityCandidates(usize),
    ArtistIdentityHistory(usize),
    ArtistIdentityDetach(bool),
    ConfirmArtistIdentityDetach,
    SelectGenre(String),
    SetGenreSort(GenreSort),
    OpenPlaylist(String),
    SetPlaylistSearch(String),
    ReorderPlaylistSelection {
        to_end: bool,
    },
    ImportExternalPlaylist,
    OpenPlaylistMigration,
    EditPlaylist {
        id: String,
        mode: crate::dialogs::PlaylistDialogMode,
    },
    CreatePlaylist {
        aggregate: bool,
    },
    RateTrack {
        track_id: String,
        steps: Option<u8>,
        token: Option<twilight_core::twilight_db::music_ratings::RatingToken>,
    },
    ApplyFocusRules(Vec<FocusRuleItem>),
    OpenImportSettings,
    OpenAnalyticsClear,
    BatchPlaySelected(Vec<SelectionRange>),
    Analytics(AnalyticsAction),
    Curation(CurationAction),
    Maintenance(MaintenanceAction),
    OpenOnlineConnect,
    OpenPluginsTool,
    OpenOnlineLogin(String),
    ToggleDashboardCurrent(String),
    TogglePlayPauseHero(String),
    StepPlayback(isize),
    SeekPlaybackRatio(f64),
    SetPlaybackVolume(f64),
    TogglePlaybackMute,
    CyclePlayMode,
    TogglePlaybackFavorite(Option<String>),
    OpenQueueDrawer,
    OpenPlayingLyrics,
    OpenAudioPanel,
    OpenNcmToplist(String),
    NavigatePage(String),
}

/// A query-backed row source. Unlike `model.tracks` (home preview/tour data), its
/// total covers the entire database view and its callback hydrates visible rows.
#[derive(Clone)]
pub struct LibraryRowsSource {
    pub total: usize,
    /// Album header facts follow the loaded table pages as the viewport moves.
    pub sample: Option<Arc<std::sync::Mutex<LibrarySampleWindow>>>,
    /// Album readers return header facts with the rows. The view publishes the
    /// facts only when it presents that range.
    pub read_render: Option<LibraryRenderRead>,
    pub read: Arc<
        dyn Fn(std::ops::Range<usize>) -> Result<Vec<(usize, LibraryTrackItem)>, RowsReadError>
            + Send
            + Sync,
    >,
}

pub type LibraryRenderRead = Arc<
    dyn Fn(std::ops::Range<usize>) -> Result<(Vec<(usize, LibraryTrackItem)>, LibrarySampleWindow), RowsReadError>
        + Send
        + Sync,
>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibrarySampleWindow {
    pub range: std::ops::Range<usize>,
    pub genres: Vec<String>,
    pub quality_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowsReadError {
    Stale,
    Failed(String),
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
    pub fn track_context_handler(
        &self,
        track_id: String,
        row_index: Option<usize>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        let actions = self.clone();
        move |event, _, cx| {
            actions.dispatch(&LocalPagesAction::OpenTrackContext {
                track_id: track_id.clone(),
                row_index,
                x: event.position.x.into(),
                y: event.position.y.into(),
            });
            cx.stop_propagation();
        }
    }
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
