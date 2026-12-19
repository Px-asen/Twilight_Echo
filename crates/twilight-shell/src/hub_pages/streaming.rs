use super::*;

mod browse;
mod collection;
mod home;

use browse::{render_streaming_discover, render_streaming_search};
use collection::{render_streaming_cloud, render_streaming_detail, render_streaming_library};
use home::render_streaming_home;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingTab {
    #[default]
    Home,
    Discover,
    Library,
    Cloud,
    Search,
}

impl StreamingTab {
    pub const fn all() -> [Self; 5] {
        [
            Self::Home,
            Self::Discover,
            Self::Library,
            Self::Cloud,
            Self::Search,
        ]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Home, UiLocale::EnUs) => "Home",
            (Self::Home, UiLocale::ZhCn) => "推荐首页",
            (Self::Discover, UiLocale::EnUs) => "Discover",
            (Self::Discover, UiLocale::ZhCn) => "发现广场",
            (Self::Library, UiLocale::EnUs) => "My Library",
            (Self::Library, UiLocale::ZhCn) => "我的音乐库",
            (Self::Cloud, UiLocale::EnUs) => "Music Cloud",
            (Self::Cloud, UiLocale::ZhCn) => "音乐云盘",
            (Self::Search, UiLocale::EnUs) => "Search",
            (Self::Search, UiLocale::ZhCn) => "搜索",
        }
    }

    pub const fn icon(self) -> ThemeIconSlot {
        match self {
            Self::Home => ThemeIconSlot::NavigationHome,
            Self::Discover => ThemeIconSlot::NavigationStreaming,
            Self::Library => ThemeIconSlot::LibraryPlaylist,
            Self::Cloud => ThemeIconSlot::NavigationCloud,
            Self::Search => ThemeIconSlot::NavigationSearch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingSearchKind {
    #[default]
    Songs,
    Albums,
    Playlists,
    Artists,
}

impl StreamingSearchKind {
    pub const fn all() -> [Self; 4] {
        [Self::Songs, Self::Albums, Self::Playlists, Self::Artists]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Songs, UiLocale::EnUs) => "Songs",
            (Self::Songs, UiLocale::ZhCn) => "歌曲",
            (Self::Albums, UiLocale::EnUs) => "Albums",
            (Self::Albums, UiLocale::ZhCn) => "专辑",
            (Self::Playlists, UiLocale::EnUs) => "Playlists",
            (Self::Playlists, UiLocale::ZhCn) => "歌单",
            (Self::Artists, UiLocale::EnUs) => "Artists",
            (Self::Artists, UiLocale::ZhCn) => "歌手",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingSortField {
    #[default]
    Default,
    Title,
    Artist,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamingDetailKind {
    DailyMix,
    Playlist,
    Album,
    Toplist,
    Liked,
    Artist,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingProviderOption {
    pub id: String,
    pub name: String,
    pub accent_color: Option<String>,
    pub available: bool,
    pub logged_in: bool,
    pub supports_home: bool,
    pub supports_discovery: bool,
    pub supports_library: bool,
    pub supports_cloud: bool,
    pub supports_albums: bool,
    pub supports_artists: bool,
    pub user_display: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingTrackItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub duration_sec: f64,
    pub cover_url: Option<String>,
    pub explicit: bool,
    pub liked: bool,
    pub downloadable: bool,
    pub mv_id: Option<String>,
    pub source_label: Option<String>,
    pub cloud_song_id: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingPlaylistCard {
    pub id: String,
    pub title: String,
    pub creator: String,
    pub cover_url: Option<String>,
    pub track_count: usize,
    pub play_count_text: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingAlbumCard {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub cover_url: Option<String>,
    pub year: Option<String>,
    pub release_type: Option<String>,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingArtistCard {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub alias: Option<String>,
    pub track_count: usize,
    pub album_count: usize,
    pub followed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingToplistCard {
    pub id: String,
    pub name: String,
    pub cover_url: Option<String>,
    pub update_frequency: String,
    pub preview_tracks: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingRecSection {
    pub key: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub tracks: Vec<StreamingTrackItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingDiscoveryCategory {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudPendingFile {
    pub handle: String,
    pub name: String,
    pub format: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudTransferTaskItem {
    pub transfer_id: String,
    pub kind: String,
    pub handle: Option<String>,
    pub cloud_song_id: Option<String>,
    pub file_name: String,
    pub stage: String,
    pub percent: Option<f32>,
    pub bytes_transferred: u64,
    pub bytes_total: Option<u64>,
    pub message: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingDetailState {
    pub kind: StreamingDetailKind,
    pub item_id: String,
    pub title: String,
    pub subtitle: String,
    pub cover_url: Option<String>,
    pub description: Option<String>,
    pub tracks: Vec<StreamingTrackItem>,
    pub artist_albums: Vec<StreamingAlbumCard>,
    pub sort: StreamingSortField,
    pub ascending: bool,
    pub filter_query: String,
    pub loading: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamingPageModel {
    #[serde(default)]
    pub search_status: StreamingSearchStatus,
    pub active_provider_id: String,
    pub providers: Vec<StreamingProviderOption>,
    pub active_tab: StreamingTab,
    pub search_query: String,
    pub search_kind: StreamingSearchKind,
    pub search_source_filter: String,
    pub search_source_options: Vec<String>,
    pub search_loading: bool,
    pub search_error: Option<String>,
    pub search_total: usize,
    pub search_has_more: bool,
    pub search_tracks: Vec<StreamingTrackItem>,
    pub search_albums: Vec<StreamingAlbumCard>,
    pub search_playlists: Vec<StreamingPlaylistCard>,
    pub search_artists: Vec<StreamingArtistCard>,
    pub daily_tracks: Vec<StreamingTrackItem>,
    pub personal_fm_track: Option<StreamingTrackItem>,
    pub personal_fm_active: bool,
    pub rec_sections: Vec<StreamingRecSection>,
    pub recommend_playlists: Vec<StreamingPlaylistCard>,
    pub toplists: Vec<StreamingToplistCard>,
    pub toplists_expanded: bool,
    pub discovery_categories: Vec<StreamingDiscoveryCategory>,
    pub selected_category: String,
    pub discovery_order: String,
    pub discovery_high_quality: bool,
    pub discovery_playlists: Vec<StreamingPlaylistCard>,
    pub discovery_has_more: bool,
    pub liked_tracks: Vec<StreamingTrackItem>,
    pub user_playlists: Vec<StreamingPlaylistCard>,
    pub cloud_songs: Vec<StreamingTrackItem>,
    pub cloud_total: usize,
    pub cloud_has_more: bool,
    pub cloud_pending_files: Vec<CloudPendingFile>,
    pub cloud_transfers: Vec<CloudTransferTaskItem>,
    pub detail: Option<StreamingDetailState>,
    pub selected_track_ids: BTreeSet<String>,
    pub current_playing_track_id: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDownloadTaskSummary {
    pub id: String,
    pub provider_id: String,
    pub title: String,
    pub artist: String,
    pub requested_quality: String,
    pub actual_quality: Option<String>,
    pub quality_verified: bool,
    pub status: String,
    pub progress: f64,
    pub file_size: Option<u64>,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub indexed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamingSearchStatus {
    #[serde(default)]
    pub can_manage_ncm_playlists: bool,
    /// The original search range is page-relative. Navigation history copies it with the results.
    #[serde(skip)]
    pub selection_anchor: Option<usize>,
    #[serde(skip)]
    pub selection_context: Option<(String, StreamingSearchKind, String)>,
    pub native: bool,
    pub offset: usize,
    pub source_open: bool,
    #[serde(default)]
    pub available_kinds: Vec<StreamingSearchKind>,
    #[serde(default)]
    pub unavailable_sources: Vec<String>,
    #[serde(default)]
    pub display_offset: usize,
    #[serde(default)]
    pub double_click_to_play: bool,
    pub sources: Vec<(String, String)>,
    #[serde(default)]
    pub source_icons: std::collections::BTreeMap<String, String>,
    pub warnings: Vec<String>,
    pub busy: bool,
    pub notice: Option<String>,
    pub action_error: Option<String>,
    #[serde(default)]
    pub collections: Vec<StreamingCollectionItem>,
    #[serde(default)]
    pub metadata_links: std::collections::BTreeMap<String, SearchMetadataLinks>,
    #[serde(default)]
    pub detail: Option<StreamingCollectionItem>,
    #[serde(default)]
    pub total_unknown: bool,
    #[serde(default)]
    pub context_menu_row: Option<usize>,
    #[serde(default)]
    pub context_menu_pos: Option<[f32; 2]>,
    #[serde(default)]
    pub context_menu_track_ids: Vec<String>,
    #[serde(default)]
    pub context_menu_has_mv: bool,
    #[serde(default)]
    pub context_menu_has_local: bool,
    #[serde(default)]
    pub context_menu_can_like_provider: bool,
    #[serde(default)]
    pub context_menu_can_download: bool,
    #[serde(default)]
    pub context_menu_local_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub context_menu_aggregate_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub context_menu_provider_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub downloads_panel_open: bool,
    #[serde(default)]
    pub download_tasks: Vec<SearchDownloadTaskSummary>,
    #[serde(skip)]
    pub pending_open_mv: Option<(u64, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMetadataLinks {
    pub artist: bool,
    pub album: bool,
    pub artists: Vec<SearchArtistLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArtistLink {
    pub id: Option<String>,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingCollectionItem {
    pub key: String,
    pub kind: StreamingSearchKind,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub count: Option<usize>,
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamingAction {
    SelectTab(StreamingTab),
    SelectProvider(String),
    RequestLogin(String),
    UpdateSearchQuery(String),
    SubmitSearch(String),
    SetSearchKind(StreamingSearchKind),
    SetSearchSource(String),
    ToggleSearchSource(bool),
    PreviousSearchPage,
    RetrySearch,
    CancelSearch,
    LoadMoreSearch,
    PlayTrack {
        row:usize,
        track_id: String,
        context_key: String,
    },
    PlayAll(String),
    ToggleLikeTrack(String),
    EnqueueTrack(String),
    AddTrackToPlaylist(String),
    DownloadTrack(String),
    OpenMv(String),
    RefreshDaily,
    StartPersonalFm,
    NextPersonalFm,
    TrashPersonalFm(String),
    RefreshToplists,
    OpenToplist(String),
    ToggleToplistsExpanded,
    SelectDiscoveryCategory(String),
    SetDiscoveryOrder(String),
    ToggleDiscoveryHighQuality,
    LoadMoreDiscovery,
    OpenPlaylist(String),
    OpenAlbum(String),
    OpenArtist(String),
    RefreshCloud,
    ChooseCloudFiles,
    UploadCloudHandle(String),
    RemoveCloudHandle(String),
    DownloadCloudSong(String),
    CancelCloudTransfer(String),
    CloseDetail,
    SetDetailSort(StreamingSortField),
    ToggleDetailSortDirection,
    UpdateDetailFilter(String),
    ToggleSelectTrack(String),
    SearchTrackClick { row: usize, track_id: String, count: usize, control: bool, shift: bool },
    SelectSearchPage,
    ClearSelection,
    BatchFavoriteSelected,
    PickSearchNcmPlaylist,
    PlayNextTrack(String),
    CopyTrackNames(Vec<String>),
    OpenTrackArtist {
        track_id: String,
        artist_id: Option<String>,
        artist_name: String,
    },
    OpenTrackAlbum {
        track_id: String,
        album_id: Option<String>,
        album_name: String,
    },
    OpenTrackInfo(String),
    LikeProviderTrack(Vec<String>),
    AddTracksToPlaylist {
        track_ids: Vec<String>,
        playlist_id: Option<String>,
        new_name: Option<String>,
    },
    AddTracksToProviderPlaylist {
        track_ids: Vec<String>,
        playlist_id: String,
    },
    AddTracksToAggregate {
        track_ids: Vec<String>,
        aggregate_id: Option<String>,
        new_name: Option<String>,
    },
    DownloadTrackWithQuality {
        track_id: String,
        quality: String,
    },
    BatchDeleteLocalSelected,
    OpenTrackContextMenu {
        row: usize,
        track_id: String,
        pos_x: f32,
        pos_y: f32,
    },
    CloseTrackContextMenu,
    OpenDownloadsPanel,
    CloseDownloadsPanel,
    RetryDownloadTask(String),
    CancelDownloadTask(String),
    PlayDownloadedTask(String),
    AddDownloadedToLibrary(String),
    RevealDownloadedTask(String),
}

pub type StreamingActions = ActionBus<StreamingAction>;

/// Filters and sorts a detail view track slice deterministically by query and sort key.
pub fn filtered_sorted_detail_tracks(detail: &StreamingDetailState) -> Vec<&StreamingTrackItem> {
    let q = detail.filter_query.trim().to_ascii_lowercase();
    let mut rows: Vec<&StreamingTrackItem> = detail
        .tracks
        .iter()
        .filter(|t| {
            q.is_empty()
                || t.title.to_ascii_lowercase().contains(&q)
                || t.artist.to_ascii_lowercase().contains(&q)
                || t.album.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if detail.sort != StreamingSortField::Default {
        rows.sort_by(|a, b| {
            let ord = match detail.sort {
                StreamingSortField::Default => std::cmp::Ordering::Equal,
                StreamingSortField::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
                StreamingSortField::Artist => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
                StreamingSortField::Duration => a
                    .duration_sec
                    .partial_cmp(&b.duration_sec)
                    .unwrap_or(std::cmp::Ordering::Equal),
            };
            if detail.ascending { ord } else { ord.reverse() }
        });
    }
    rows
}

#[derive(Clone, IntoElement)]
pub struct StreamingPageView {
    search_player_rect:Option<crate::metrics::ShellRect>,
    available_width: Option<f32>,
    pub model: StreamingPageModel,
    pub actions: StreamingActions,
}

impl StreamingPageView {
    pub fn search_player_rect(mut self,rect:Option<crate::metrics::ShellRect>)->Self{self.search_player_rect=rect;self}
    pub fn available_width(mut self, width: f32) -> Self {
        self.available_width = Some(width);
        self
    }

    pub fn new(model: StreamingPageModel, actions: StreamingActions) -> Self {
        Self {
            model,
            actions,
            available_width: None,
            search_player_rect:None,
        }
    }

    fn active_provider(&self) -> Option<&StreamingProviderOption> {
        self.model
            .providers
            .iter()
            .find(|p| p.id == self.model.active_provider_id)
            .or_else(|| self.model.providers.first())
    }
}

impl RenderOnce for StreamingPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        if self.model.active_tab == StreamingTab::Search && self.model.search_status.native {
            let width = self
                .available_width
                .unwrap_or(window.viewport_size().width.as_f32());
            return search_page::render(&self.model, &self.actions, width,self.search_player_rect, window, cx, &pal);
        }
        let provider = self.active_provider().cloned();
        let provider_name = provider
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| l(locale, "网易云音乐", "NetEase Cloud Music").to_string());
        let logged_in = provider.as_ref().is_some_and(|p| p.logged_in);

        let body: AnyElement = if let Some(detail) = &self.model.detail {
            render_streaming_detail(detail, &self.model, &self.actions, locale, window, cx, &pal)
        } else {
            match self.model.active_tab {
                StreamingTab::Home => render_streaming_home(
                    &self.model,
                    logged_in,
                    &provider_name,
                    &self.actions,
                    locale,
                    &pal,
                ),
                StreamingTab::Discover => {
                    render_streaming_discover(&self.model, &self.actions, locale, &pal)
                }
                StreamingTab::Library => {
                    render_streaming_library(&self.model, logged_in, &self.actions, locale, &pal)
                }
                StreamingTab::Cloud => {
                    render_streaming_cloud(&self.model, logged_in, &self.actions, locale, &pal)
                }
                StreamingTab::Search => {
                    render_streaming_search(&self.model, &self.actions, locale, &pal)
                }
            }
        };

        let is_search = self.model.active_tab == StreamingTab::Search;
        let show_providers = matches!(
            self.model.active_tab,
            StreamingTab::Home | StreamingTab::Discover | StreamingTab::Library
        );

        let search_focus = make_focus_handle("streaming-search-bar", window, cx);
        let bus_search_chg = self.actions.clone();
        let bus_search_sub = self.actions.clone();
        let bus_search_clr = self.actions.clone();
        let top_search =
            SearchField::new("streaming-unified-search", self.model.search_query.clone())
                .placeholder(l(
                    locale,
                    "搜索歌曲、歌单、歌手",
                    "Search songs, playlists, artists",
                ))
                .track_focus(search_focus)
                .on_change(move |q, win, _| {
                    bus_search_chg.emit(&StreamingAction::UpdateSearchQuery(q));
                    win.refresh();
                })
                .on_submit(move |q, _, _| {
                    bus_search_sub.emit(&StreamingAction::SubmitSearch(q.to_string()));
                })
                .on_clear(move |win, _| {
                    bus_search_clr.emit(&StreamingAction::UpdateSearchQuery(String::new()));
                    win.refresh();
                })
                .w(px(340.0));

        let page_title = match self.model.active_tab {
            StreamingTab::Home => l(locale, "推荐主页", "Recommended Home"),
            StreamingTab::Discover => l(locale, "发现歌单", "Discover Playlists"),
            StreamingTab::Library => l(locale, "音乐库", "Music Library"),
            StreamingTab::Cloud => l(locale, "音乐云盘", "Music Cloud"),
            StreamingTab::Search => l(locale, "搜索", "Search"),
        };
        let header_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(pal.card_border.opacity(0.6))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(page_title),
                    )
                    .when(self.model.active_tab == StreamingTab::Home, |this| {
                        this.child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "夜深了", "Late night")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(is_search, |this| this.child(top_search))
                    .when(show_providers, |this| {
                        this.children(self.model.providers.iter().enumerate().map(|(idx, opt)| {
                            let is_active = opt.id == self.model.active_provider_id;
                            let bus = self.actions.clone();
                            let pid = opt.id.clone();
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "stream-prov-pill-{idx}-{}",
                                    opt.id
                                ))))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded_full()
                                .bg(if is_active {
                                    pal.card_bg
                                } else {
                                    Hsla::transparent_black()
                                })
                                .border_1()
                                .border_color(pal.card_border)
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    bus.emit(&StreamingAction::SelectProvider(pid.clone()))
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::NavigationCloud)
                                        .size(px(14.0))
                                        .color(rgb(0xef4444)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_active { pal.fg } else { pal.fg_muted })
                                        .child(opt.name.clone()),
                                )
                        }))
                    }),
            );

        scrollable_page_frame(
            "streaming-page-scroll",
            window,
            cx,
            div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(header_row)
                .when_some(self.model.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, &pal))
                })
                .child(body),
        )
    }
}

fn render_streaming_track_row(
    idx: usize,
    track: &StreamingTrackItem,
    context_key: &str,
    playing_id: Option<&str>,
    selected_ids: &BTreeSet<String>,
    show_cloud_download: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let is_playing = playing_id == Some(track.id.as_str());
    let is_selected = selected_ids.contains(&track.id);
    let tid_play = track.id.clone();
    let tid_like = track.id.clone();
    let tid_enq = track.id.clone();
    let tid_sel = track.id.clone();
    let tid_dl = track
        .cloud_song_id
        .clone()
        .unwrap_or_else(|| track.id.clone());
    let ctx_k = context_key.to_string();

    let bus_play = actions.clone();
    let bus_like = actions.clone();
    let bus_enq = actions.clone();
    let bus_sel = actions.clone();
    let bus_dl = actions.clone();

    div()
        .id(ElementId::Name(SharedString::from(format!(
            "stream-row-{context_key}-{idx}-{}",
            track.id
        ))))
        .flex()
        .items_center()
        .gap(px(12.0))
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(pal.radius_md)
        .bg(if is_playing {
            pal.primary_soft
        } else if is_selected {
            pal.active_bg
        } else {
            Hsla::transparent_black()
        })
        .border_1()
        .border_color(if is_playing {
            pal.primary_line
        } else {
            Hsla::transparent_black()
        })
        .hover(move |s| s.bg(pal.hover_bg))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "stream-sel-{context_key}-{idx}"
                ))))
                .w(px(28.0))
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(if is_playing {
                    pal.primary
                } else {
                    pal.fg_muted
                })
                .on_click(move |_, _, _| {
                    bus_sel.emit(&StreamingAction::ToggleSelectTrack(tid_sel.clone()))
                })
                .child(format!("{:02}", idx + 1)),
        )
        .child(CoverImg::new(track.cover_url.clone(), px(42.0), px(8.0)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_shrink(1.0)
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_playing { pal.primary } else { pal.fg })
                                .child(track.title.clone()),
                        )
                        .when(track.explicit, |this| {
                            this.child(div().flex_shrink_0().child(ExplicitBadge::new()))
                        })
                        .when_some(track.bitrate_kbps, |this, kbps| {
                            this.child(hub_badge(format!("{kbps}k"), HubBadgeTone::Neutral, pal))
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(format!("{} · {}", track.artist, track.album)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .when_some(track.mv_id.clone(), |this, mv_id| {
                    let bus_mv = actions.clone();
                    this.child(
                        BohrButton::new(format!("stream-mv-{context_key}-{idx}"), "MV")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, _, _| {
                                bus_mv.emit(&StreamingAction::OpenMv(mv_id.clone()))
                            }),
                    )
                })
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(format_duration_mmss(track.duration_sec)),
                )
                .child(
                    BohrIconButton::new(
                        format!("stream-like-{context_key}-{idx}"),
                        if track.liked {
                            ThemeIconSlot::PlaybackFavoriteActive
                        } else {
                            ThemeIconSlot::PlaybackFavorite
                        },
                    )
                    .size(px(28.0), px(14.0))
                    .active(track.liked)
                    .on_click(move |_, _, _| {
                        bus_like.emit(&StreamingAction::ToggleLikeTrack(tid_like.clone()))
                    }),
                )
                .child(
                    BohrIconButton::new(
                        format!("stream-enq-{context_key}-{idx}"),
                        ThemeIconSlot::LibraryAdd,
                    )
                    .size(px(28.0), px(14.0))
                    .on_click(move |_, _, _| {
                        bus_enq.emit(&StreamingAction::EnqueueTrack(tid_enq.clone()))
                    }),
                )
                .when(show_cloud_download || track.downloadable, |this| {
                    let bus_d = bus_dl.clone();
                    let id_d = tid_dl.clone();
                    this.child(
                        BohrButton::new(
                            format!("stream-dl-{context_key}-{idx}"),
                            l(locale, "下载", "Download"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| {
                                let act = if show_cloud_download {
                                    StreamingAction::DownloadCloudSong(id_d.clone())
                                } else {
                                    StreamingAction::DownloadTrack(id_d.clone())
                                };
                                bus_d.emit(&act);
                            }),
                    )
                })
                .child(
                    BohrIconButton::new(
                        format!("stream-play-{context_key}-{idx}"),
                        ThemeIconSlot::PlaybackPlay,
                    )
                    .size(px(30.0), px(14.0))
                    .variant(BohrButtonVariant::Soft)
                    .on_click(move |_, _, _| {
                        bus_play.emit(&StreamingAction::PlayTrack {
                            row:idx,
                            track_id: tid_play.clone(),
                            context_key: ctx_k.clone(),
                        });
                    }),
                ),
        )
        .into_any_element()
}

fn render_playlist_card_grid(
    playlists: &[StreamingPlaylistCard],
    prefix: &str,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    div()
        .grid()
        .grid_cols(4)
        .gap(px(14.0))
        .children(playlists.iter().enumerate().map(|(i, pl)| {
            let pid = pl.id.clone();
            let bus = actions.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{prefix}-{i}-{}",
                    pl.id
                ))))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover_bg))
                .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenPlaylist(pid.clone())))
                .child(CoverImg::new(pl.cover_url.clone(), px(110.0), px(12.0)))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .text_ellipsis()
                        .child(pl.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .text_ellipsis()
                        .child(if locale.is_en() {
                            format!("{} · {} tracks", pl.creator, pl.track_count)
                        } else {
                            format!("{} · {} 首", pl.creator, pl.track_count)
                        }),
                )
        }))
        .into_any_element()
}
