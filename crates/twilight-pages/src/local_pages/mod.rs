//! Theme-adaptive Home variants, 100k virtualized SongList & detail views, Playlists, Recent, and Analytics.

#[path = "../album_detail.rs"]
pub(crate) mod album_detail;

mod analytics;
pub mod catalog_table;
mod library_css;
pub(crate) mod playlist_css;
pub mod collection_grid;
pub mod album_card;
pub mod artist_style;
mod collection_toolbar;
mod cover_cache;
pub mod exploration;
pub mod focus;
mod focus_legacy;
mod original_focus;
pub mod genres;
mod helpers;
mod folder_grid;
pub mod online_catalog;
pub mod people_search;
pub mod people_personal;
mod home_lower;
mod home_css;
mod home_shelves_css;
pub mod echo_kit;
mod echo_wordmark;
mod folder_echo;
mod shelf_echo;
mod playlist_echo;
mod genre_echo;
mod genre_detail_echo;
mod online_feed;
mod online_dashboard_view;
mod online_echo;
pub use online_dashboard_view::AppearanceDashboard;
mod home_variants;
mod home_locator;
mod catalog_locator;
pub use home_locator::HomeChrome;
pub mod maintenance;
pub mod playlists;
pub mod recent;
mod row_cache;
pub mod song_list;
mod song_echo;
mod album_echo;
mod artist_echo;
mod album_departure;
pub mod tags;
mod types;

pub use analytics::analytics_has_history_data;
pub use types::*;

use gpui::prelude::*;
use gpui::{Context, Pixels, Point, Render, UniformListScrollHandle, Window, div, rgb};
use std::sync::Arc;
use twilight_theme::ThemeMode;

/// Interactive GPUI renderer for Home, SongList (100k VirtualTable/VirtualGrid + SelectionLease), Playlists, Recent, and Analytics.
pub struct LocalPagesView {
    /// Isolated appearance specimen, matching SongList's previewTracks boundary.
    pub appearance_preview: bool,
    /// Only the detached, paint-only album presentation omits Teleport content.
    pub(super) album_unmounted: bool,
    pub(super) album_root_removed: bool,
    album_departure: std::cell::RefCell<Option<std::rc::Rc<album_departure::AlbumDepartureData>>>,
    pub genre_scroll:gpui::ScrollHandle,
    pub genre_browser:Option<gpui::Entity<crate::genre_browse::Panel>>,
    pub music_focus:Option<gpui::Entity<crate::music_focus::Panel>>,
    pub genre_workspace:Option<gpui::Entity<crate::genre_workspace::Workspace>>,
    pub genre_custom_open:bool,pub genre_custom_busy:bool,pub genre_custom_draft:String,pub custom_genres:Vec<String>,

    pub artist_profile_panel:Option<gpui::AnyView>,
    pub artist_track_section:bool,
    playlist_content_width: f32,
    folder_content_width: f32,
    collection_grid_state: collection_grid::GridState,
    pub home_host_width: Option<f32>,
    /// Use the resolved home-page presentation, not transient auto-hide hover visibility.
    pub home_bar_yields_transport: bool,
    home_locator:home_locator::HomeLocator,
    pub home_chrome: HomeChrome,
    pub catalog_motion_ms:u32,
    catalog_locator:catalog_locator::Locator,
    pub home_signal:Option<gpui::Entity<crate::home_signal::SignalPanel>>,
    pub online_runtime:Option<Arc<twilight_core::TwilightRuntime>>,
    online_feed:Option<gpui::Entity<online_feed::Feed>>,
    pub online_artwork:Option<Arc<dyn Fn(&serde_json::Value,twilight_core::ArtworkSize)->Option<String>+Send+Sync>>,
    pub online_catalog: Option<online_catalog::Status>,
    pub people_search: Option<gpui::Entity<people_search::Panel>>,
    pub manual_source_picker:Option<(String,gpui::AnyView)>,
    pub manual_member_tools_enabled:bool,
    pub context_menu: Option<(Point<Pixels>, Vec<twilight_ui::ContextMenuEntry>)>,
    pub model: LocalPagesViewModel,
    pub actions: LocalPagesActions,
    pub selection: SelectionLeaseManager,
    pub catalog_anchor: Option<usize>,
    pub catalog_gesture: catalog_table::ClickSequence,
    pub table_scroll: UniformListScrollHandle,
    library_table_geometry: std::rc::Rc<std::cell::RefCell<library_css::TableGeometry>>,
    pub grid_scroll: UniformListScrollHandle,
    pub library_rows: Option<LibraryRowsSource>,
    pub(crate) row_cache: row_cache::RowCache,
    cover_cache: Option<gpui::Entity<cover_cache::CoverCache>>,
    pub aggregate_source_labels:std::collections::BTreeMap<String,String>,
    pub playlist_artwork:Option<Arc<twilight_core::ArtworkBroker>>,
    pub aggregate_error:String,
    pub aggregate_view:Option<Arc<twilight_core::twilight_db::playlist_view::PlaylistSnapshot>>,
    home_ambient: Arc<twilight_gpu_fx::ambient::AmbientSurface>,
    home_animation_started: std::time::Instant,
    home_visual_clock: Option<chrono::DateTime<chrono::FixedOffset>>,
    home_visual_frame: Option<f32>,
    pub(super) archive_tab: Option<bool>,
    pub(super) archive_page: usize,
    pub(super) nh_tab: usize,
    pub(super) sf_tab: Option<usize>,
    pub(super) sf_album_page: usize,
    analytics_width: f32,
    analytics_selected_day: Option<String>,
    pub(super) analytics_rhythm_expanded: bool,
    pub(super) analytics_formats_expanded: bool,
    pub(super) analytics_rankings_expanded: bool,
    pub(super) analytics_footprint_expanded: bool,
    pub(super) analytics_footprint_page: usize,
    pub(super) analytics_hover_rhythm_idx: Option<usize>,
    pub(super) analytics_hover_footprint_key: Option<String>,
}

impl LocalPagesView {
    pub fn new(model: LocalPagesViewModel, actions: LocalPagesActions) -> Self {
        let selection = SelectionLeaseManager::new(
            model.tracks.len(),
            model.content_revision,
            model.history_revision,
        );
        // Deterministic clocks apply only to an explicitly isolated test profile.
        let test_profile = std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some();
        let home_visual_clock = test_profile
            .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_DATE").ok())
            .flatten()
            .map(|value| {
                chrono::DateTime::parse_from_rfc3339(&value).expect("invalid visual test date")
            });
        let home_visual_frame = test_profile
            .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS").ok())
            .flatten()
            .map(|value| value.parse::<f32>().expect("invalid visual test frame"));
        Self {
            appearance_preview: false,
            album_unmounted: false,
            album_root_removed: false,
            album_departure: Default::default(),
            genre_scroll:gpui::ScrollHandle::new(),genre_browser:None,genre_workspace:None,genre_custom_open:false,genre_custom_busy:false,genre_custom_draft:String::new(),custom_genres:vec![],
            music_focus:None,
            artist_profile_panel:None,artist_track_section:false,
            playlist_content_width: 1000.,
            folder_content_width: 1000.,
            collection_grid_state: Default::default(),
            home_host_width: None,
            home_bar_yields_transport: false,
            home_locator:Default::default(),
            home_chrome:Default::default(),
            catalog_motion_ms:280, catalog_locator:Default::default(),
            home_signal:None,online_runtime:None,online_feed:None,online_artwork:None,
            online_catalog: None,
            people_search: None,
            manual_source_picker:None,
            manual_member_tools_enabled:false,
            context_menu: None,
            model,
            actions,
            selection,
            catalog_anchor: None,
            catalog_gesture: Default::default(),
            table_scroll: UniformListScrollHandle::new(),
            library_table_geometry: Default::default(),
            grid_scroll: UniformListScrollHandle::new(),
            library_rows: None, row_cache: Default::default(), cover_cache: None,
            playlist_artwork:None,aggregate_error:String::new(),aggregate_view:None,aggregate_source_labels:Default::default(),
            home_ambient: Arc::new(twilight_gpu_fx::ambient::AmbientSurface::new(
                twilight_gpu_fx::ambient::AmbientState {
                    accent: [0.0; 4],
                    cyan: [0.0; 4],
                    seconds: 0.0,
                    scale: 1.0,
                },
            )),
            home_animation_started: std::time::Instant::now(),
            home_visual_clock,
            home_visual_frame,
            archive_tab: None,
            archive_page: 0,
            nh_tab: 0,
            sf_tab: None,
            sf_album_page: 0,
            analytics_width: 1000.,
            analytics_selected_day: None,
            analytics_rhythm_expanded: false,
            analytics_formats_expanded: false,
            analytics_rankings_expanded: false,
            analytics_footprint_expanded: false,
            analytics_footprint_page: 0,
            analytics_hover_rhythm_idx: None,
            analytics_hover_footprint_key: None,
        }
    }

    /// Local files have their own image completion notifications. Only provider
    /// covers need a redraw when the artwork broker publishes a new revision.
    pub fn awaiting_artwork(&self) -> bool {
        match self.model.route {
            LocalPageRoute::Home => self.online_feed.is_some(),
            LocalPageRoute::SongList => self.row_cache.awaiting_artwork()
                || (matches!(self.model.song_display_mode, SongListDisplayMode::AlbumGrid | SongListDisplayMode::ArtistGrid)
                    && self.model.collection_grid.as_ref().is_some_and(|g| !g.artwork.is_empty())),
            LocalPageRoute::Playlists => self.model.playlists.iter().any(|card| {
                card.cover_url.as_deref().is_some_and(|url| url.starts_with("twilight-media://image/native-"))
            }),
            LocalPageRoute::RecentPlayback | LocalPageRoute::ListeningAnalytics => false,
        }
    }

    pub fn set_library_rows(&mut self, source: LibraryRowsSource) {
        self.selection.sync_revision(
            source.total,
            self.model.content_revision,
            self.model.history_revision,
        );
        self.row_cache.sync_source(Some(&source));
        self.library_rows = Some(source);
    }

    pub fn update_model(&mut self, model: LocalPagesViewModel) {
        self.selection.sync_revision(
            self.library_rows
                .as_ref()
                .map_or(model.tracks.len(), |source| source.total),
            model.content_revision,
            model.history_revision,
        );
        self.model = model;
    }
}

impl Render for LocalPagesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.row_cache.sync_source(if self.model.route == LocalPageRoute::SongList {
            self.library_rows.as_ref()
        } else {
            None
        });
        self.row_cache.set_artwork(self.playlist_artwork.as_ref());
        let dark = self.model.theme_mode == ThemeMode::Dark;
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x111827) };
        if self.model.route == LocalPageRoute::Home
            && self.model.total_library_tracks == 0
            && resolve_home_variant(self.model.home_page_mode,0,self.model.preset_id)==HomeVariant::LocalHome
            && self.home_visual_frame.is_none()
        {
            window.request_animation_frame();
        }
        if self.model.route!=LocalPageRoute::Home {self.home_locator.reset(None);self.online_feed=None;}
        let content = match self.model.route {
            LocalPageRoute::Home => self.render_home(dark, window, cx),
            LocalPageRoute::SongList
                if self.model.detail_section == LibraryDetailSection::LibraryMaintenance =>
            {
                self.render_maintenance_page(dark, window, cx)
            }
            LocalPageRoute::SongList => self.render_song_list(dark, window, cx),
            LocalPageRoute::Playlists if self.song_echo_on(window, cx) => self.render_playlists_echo(window, cx),
            LocalPageRoute::Playlists => self.render_playlists(window, cx),
            LocalPageRoute::RecentPlayback => self.render_recent(dark, cx),
            LocalPageRoute::ListeningAnalytics => self.render_analytics(dark, window, cx),
        };
        let mut root = div().size_full().text_color(ink).child(content);
        let picker = self.manual_source_picker.as_ref().filter(|(id, _)| {
            self.model.route == LocalPageRoute::SongList
                && self.model.detail_section == LibraryDetailSection::PlaylistDetail
                && self.model.selected_playlist.as_ref().is_some_and(|p| &p.id == id)
        });
        if let Some((_, picker)) = picker {
            root = root.child(picker.clone());
        } else if let Some((position, entries)) = &self.context_menu {
            let select = self.actions.clone();
            let dismiss = self.actions.clone();
            root = root.child(
                twilight_ui::ContextMenuOverlay::new("library-context", entries.clone())
                    .position(*position)
                    .on_select(move |id, _, _| {
                        select.dispatch(&LocalPagesAction::ContextCommand(id.to_string()))
                    })
                    .on_dismiss(move |_, _| dismiss.dispatch(&LocalPagesAction::DismissContext)),
            );
        }
        if picker.is_none() {
            self.manual_source_picker = None;
        }
        if matches!(self.model.route, LocalPageRoute::SongList | LocalPageRoute::Playlists) {
            let cache = self.cover_cache.get_or_insert_with(|| cover_cache::CoverCache::new(cx));
            gpui::image_cache(cache.clone()).size_full().child(root).into_any_element()
        } else {
            root.into_any_element()
        }
    }
}
