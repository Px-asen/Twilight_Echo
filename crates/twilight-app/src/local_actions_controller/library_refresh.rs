use super::*;
use twilight_core::twilight_db::{
    album_view::AlbumViewState,
    playlist_view::{PlaylistQuery, PlaylistSnapshot},
};
use twilight_pages::local_pages::{
    LibraryRowsSource, LocalPagesViewModel, focus::CurationFolderItem,
};

/// Keep at most one running read and one replacement. SQLite work already in
/// progress can finish, but its result cannot replace a newer request.
pub(super) struct Latest<T> {
    generation: u64,
    running: bool,
    pending: Option<T>,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            running: false,
            pending: None,
        }
    }
}

impl<T> Latest<T> {
    pub(super) fn replace(&mut self, request: Option<T>) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = request;
    }

    pub(super) fn start(&mut self) -> Option<(u64, T)> {
        if self.running {
            return None;
        }
        let request = self.pending.take()?;
        self.running = true;
        Some((self.generation, request))
    }

    pub(super) fn finish(&mut self, generation: u64) -> bool {
        self.running = false;
        self.generation == generation
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    page: String,
    route: LocalPageRoute,
    section: LibraryDetailSection,
    mode: SongListDisplayMode,
    album: Option<String>,
    artist: Option<String>,
    playlist: Option<String>,
    folder: Option<String>,
    genre: Option<String>,
}

impl Owner {
    pub(super) fn current(app: &TwilightDesktopApp, cx: &App) -> Self {
        let m = &app.local_pages.read(cx).model;
        Self {
            page: app.shell.read(cx).model.active_page_id.clone(),
            route: m.route,
            section: m.detail_section,
            mode: m.song_display_mode,
            album: m.selected_album.as_ref().map(|a| a.id.clone()),
            artist: m.selected_artist.as_ref().map(|a| a.id.clone()),
            playlist: m.selected_playlist.as_ref().map(|p| p.id.clone()),
            folder: m.curation.active_folder.clone(),
            genre: m.active_genre.clone(),
        }
    }
}

pub(super) enum Query {
    Folders(String),
    Playlist {
        id: String,
        query: PlaylistQuery,
        state: AlbumViewState,
    },
    Library {
        query: LibraryQuery,
        table: Option<(String, AlbumViewState)>,
        anchor: Option<String>,
    },
    Detail(super::super::search_local_detail::DetailRefresh),
}

pub(super) struct Request {
    owner: Owner,
    query: Query,
    preserve_selection: bool,
}

enum Projection {
    Folders(Vec<CurationFolderItem>),
    Playlist(Arc<PlaylistSnapshot>, LibraryRowsSource),
    Detail(super::super::search_local_detail::DetailProjection),
    RemovedCollection,
    Library {
        view: Arc<Mutex<LibraryView>>,
        rows: LibraryRowsSource,
        anchor: Option<usize>,
        track: Option<String>,
        folder_duration: Option<u64>,
    },
}

pub(super) struct OverviewRequest {
    preserve_selection: bool,
    refreshed_revision: Option<i64>,
    recent_scope: twilight_core::RecentScope,
    previous_catalog: AlbumViewState,
    shelf_generation: u64,
    section: Option<curation::SectionRead>,
}

impl Query {
    fn read(self, rt: &TwilightRuntime) -> anyhow::Result<Projection> {
        let db = rt.app().db();
        let covers = CoverResolver::new(rt);
        Ok(match self {
            Self::Folders(search) => Projection::Folders(curation::read_folders(rt, &search)?),
            Self::Detail(request) => match request.read(rt) {
                Ok(detail) => Projection::Detail(detail),
                Err(e) if matches!(e.downcast_ref::<twilight_core::CoreError>(),
                    Some(twilight_core::CoreError::Db(twilight_core::twilight_db::DbError::NotFound(_)))
                ) => Projection::RemovedCollection,
                Err(e) => return Err(e),
            },
            Self::Playlist { id, query, state } => {
                let view = Arc::new(twilight_core::twilight_db::manual_members::open_view(
                    db, &id, &query, &state,
                )?);
                let rows = playlist_row_source(db.clone(), view.clone(), covers);
                Projection::Playlist(view, rows)
            }
            Self::Library {
                query,
                table,
                anchor: track,
            } => {
                use twilight_core::twilight_db::library::{
                    catalog_table_window, folder_table_window,
                };
                let view = match (table, &query.dir_path, &query.folder_roots) {
                    (Some((search, state)), Some(path), Some(roots)) => LibraryView::from_members(
                        db.clone(),
                        folder_table_window(db, path, roots, &search, &state)?,
                    ),
                    (Some((search, state)), _, _) => LibraryView::from_members(
                        db.clone(),
                        catalog_table_window(db, &search, &state)?,
                    ),
                    _ => LibraryView::open(db.clone(), &query)?,
                };
                let anchor = track
                    .as_deref()
                    .and_then(|id| view.index_of_local_track(id).ok().flatten());
                let folder_duration = query
                    .dir_path
                    .as_ref()
                    .map(|_| (view.total_duration() * 1000.).round() as u64);
                let view = Arc::new(Mutex::new(view));
                let rows = row_source(view.clone(), covers)?;
                Projection::Library {
                    view,
                    rows,
                    anchor,
                    track,
                    folder_duration,
                }
            }
        })
    }
}

impl TwilightDesktopApp {
    pub(in crate::app_controller) fn refresh_after_removal(
        &mut self,
        revision: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        // The old virtual rows can still serve cached records after the transaction commits.
        // Retire them before closing the confirmation, independently of the summary queries.
        self.dismiss_track_context(cx);
        self.library_view = None;
        self.playlist_view = None;
        self.local_pages.update(cx, |page, cx| {
            page.catalog_anchor = None;
            page.aggregate_view = None;
            install_rows(page, empty_rows(), false);
            cx.notify();
        });
        self.request_library_overview(false, revision, cx);
        self.refresh_library_view(cx);
    }

    pub(super) fn request_library_overview(
        &mut self,
        preserve_selection: bool,
        refreshed_revision: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if self.runtime.is_none() {
            return;
        }
        if !self.online_catalog.query.is_empty() {
            self.clear_online_catalog(cx);
        }
        let model = &self.local_pages.read(cx).model;
        self.local_domain
            .overview_load
            .replace(Some(OverviewRequest {
                preserve_selection,
                refreshed_revision,
                recent_scope: model.recent_scope,
                previous_catalog: model.catalog_view.clone(),
                shelf_generation: self.local_domain.playlist_shelf_generation,
                section: curation::SectionRead::active(model),
            }));
        self.start_library_overview(cx);
    }

    fn start_library_overview(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some((generation, request)) = self.local_domain.overview_load.start() else {
            return;
        };
        let recent_scope = request.recent_scope;
        let section = request.section.clone();
        let work = gpui_tokio::Tokio::spawn_result(cx, async move {
            tokio::task::spawn_blocking(move || {
                let mut data = LocalPagesViewModel {
                    recent_scope,
                    ..Default::default()
                };
                crate::library_projection::populate_library_overview(&runtime, &mut data)?;
                curation::populate_curation_summaries(&runtime, &mut data);
                if let Some(section) = section {
                    section.populate(&runtime, &mut data);
                }
                Ok(data)
            })
            .await?
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.overview_load.finish(generation) {
                    match result {
                        Ok(data) => app.install_library_overview(data, request, cx),
                        Err(error) => app.report_error(format!("刷新曲库失败：{error}"), cx),
                    }
                }
                app.start_library_overview(cx);
            });
        })
        .detach();
    }

    fn install_library_overview(
        &mut self,
        mut data: LocalPagesViewModel,
        request: OverviewRequest,
        cx: &mut Context<Self>,
    ) {
        let revision = i64::try_from(data.content_revision).unwrap_or(i64::MAX);
        let previous = &mut self.local_domain.last_seen_library_revision;
        *previous = Some(previous.unwrap_or_default().max(revision));
        let update_shelf = request.shelf_generation == self.local_domain.playlist_shelf_generation;
        let rating_generation = self.rating_generation();
        self.local_pages.update(cx, |page, cx| {
            let model = &mut page.model;
            if let Some(section) = request.section {
                section.install(&mut data, model);
            }
            model.catalog_removed_count = data.catalog_removed_count;
            model.total_library_tracks = data.total_library_tracks;
            if model.detail_section != LibraryDetailSection::PlaylistDetail {
                model.total_library_duration_sec = data.total_library_duration_sec;
            }
            if model.catalog_view == request.previous_catalog {
                model.catalog_view = data.catalog_view;
            }
            model.tracks = data.tracks;
            model.added_tracks = data.added_tracks;
            model.genre_cover_pool = data.genre_cover_pool;
            model.genres = data.genres;
            model.curation.letter_counts = data.curation.letter_counts;
            model.curation.genre_nodes = data.curation.genre_nodes;
            model.curation.genre_unmapped = data.curation.genre_unmapped;
            model.curation.genres_count = data.curation.genres_count;
            model.curation.tags = data.curation.tags;
            model.curation.tags_count = data.curation.tags_count;
            model.curation.focus_presets = data.curation.focus_presets;
            model.tags = data.tags;
            if model.recent_scope == request.recent_scope {
                model.recent_tracks = data.recent_tracks;
            }
            let shelves = data.home_shelves;
            if shelves.error.is_some()
                || (shelves.library_revision >= model.home_shelves.library_revision
                    && shelves.statistics_revision >= model.home_shelves.statistics_revision)
            {
                model.home_shelves = shelves;
            }
            if update_shelf {
                model.playlists = data.playlists;
                model.playlist_migration_conflicts = data.playlist_migration_conflicts;
                model.playlist_migration_replacements = data.playlist_migration_replacements;
                model.playlist_migration_error = data.playlist_migration_error;
            }
            cx.notify();
        });
        if request.refreshed_revision != Some(revision) {
            self.local_domain.search_refresh.take();
            self.refresh_library_view_impl(request.preserve_selection, cx);
        }
        self.refresh_clean_rating(rating_generation, cx);
    }

    pub(super) fn request_library_rows(
        &mut self,
        query: Query,
        preserve_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let owner = Owner::current(self, cx);
        if self.local_domain.library_row_owner.as_ref() != Some(&owner)
            && !matches!(&query, Query::Detail(_))
        {
            // Old results can stay visible during a filter of this table. They
            // must never be actionable under a different collection's header.
            self.library_view = None;
            self.playlist_view = None;
            self.local_pages.update(cx, |page, cx| {
                page.aggregate_view = None;
                page.catalog_anchor = None;
                if matches!(&query, Query::Folders(_)) {
                    page.model.curation.folders.clear();
                } else {
                    page.model.content_revision = page.model.content_revision.saturating_add(1);
                    page.set_library_rows(empty_rows());
                }
                cx.notify();
            });
        }
        self.local_domain.library_row_target = Some(owner.clone());
        self.local_domain.library_row_load.replace(Some(Request {
            owner,
            query,
            preserve_selection,
        }));
        self.start_library_rows(cx);
    }

    pub(super) fn start_library_rows(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some((
            generation,
            Request {
                owner,
                query,
                preserve_selection,
            },
        )) = self.local_domain.library_row_load.start()
        else {
            return;
        };
        let work = gpui_tokio::Tokio::spawn(cx, async move {
            tokio::task::spawn_blocking(move || query.read(&runtime))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result)
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.library_row_load.finish(generation) {
                    app.local_domain.library_row_target = None;
                    if Owner::current(app, cx) == owner {
                        match result {
                            Ok(Ok(projection)) => {
                                app.local_domain.library_row_owner = Some(owner);
                                app.install_background_library_rows(
                                    projection,
                                    preserve_selection,
                                    cx,
                                );
                            }
                            Ok(Err(error)) => {
                                app.report_error(format!("读取曲库失败：{error}"), cx)
                            }
                            Err(error) => {
                                app.report_error(format!("读取曲库任务失败：{error}"), cx)
                            }
                        }
                        app.settle_collection_place(cx);
                    }
                }
                app.start_library_rows(cx);
            });
        })
        .detach();
    }

    fn install_background_library_rows(
        &mut self,
        projection: Projection,
        preserve_selection: bool,
        cx: &mut Context<Self>,
    ) {
        match projection {
            Projection::RemovedCollection => {
                if let Some(target) = self.search_library_target.take() {
                    self.navigate_page_root(target.kind.as_str(), true, cx);
                }
            }
            Projection::Detail(detail) => {
                self.install_refreshed_detail(detail, preserve_selection, cx)
            }
            Projection::Folders(folders) => self.local_pages.update(cx, |page, cx| {
                page.model.curation.folders = folders;
                cx.notify();
            }),
            Projection::Playlist(view, rows) => {
                let preserve = preserve_selection
                    && self.playlist_view.as_ref().is_some_and(|old| {
                        old.playlist.id == view.playlist.id && old.entry_ids == view.entry_ids
                    });
                self.library_view = None;
                self.playlist_view = Some(view.clone());
                if view.aggregate.is_some()
                    && let Some(rt) = self.runtime.clone()
                {
                    let queue = self.event_queue.clone();
                    let id = view.playlist.id.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let labels = rt
                            .plugin_manager()
                            .list_providers_in_registration_order()
                            .await
                            .into_iter()
                            .map(|p| (p.id, p.name))
                            .collect();
                        push_event(&queue, AppEvent::AggregateLabels(id, labels));
                    })
                    .detach();
                }
                self.local_pages.update(cx, |page, cx| {
                    page.aggregate_view = view.aggregate.as_ref().map(|_| view.clone());
                    page.model.total_library_duration_sec = view.total_duration;
                    if let Some(playlist) = page.model.selected_playlist.as_mut() {
                        playlist.title = view.playlist.name.clone();
                        playlist.is_aggregate = view.aggregate.is_some();
                        playlist.track_count = view.playlist.item_count.max(0) as usize;
                    }
                    install_rows(page, rows, preserve);
                    cx.notify();
                });
            }
            Projection::Library {
                view,
                rows,
                anchor,
                track,
                folder_duration,
            } => {
                let preserve = preserve_selection
                    && self
                        .library_view
                        .as_ref()
                        .and_then(|old| old.try_lock().ok().zip(view.try_lock().ok()))
                        .is_some_and(|(old, new)| old.same_row_order(&new));
                self.playlist_view = None;
                self.library_view = Some(view);
                self.local_pages.update(cx, |page, cx| {
                    if let Some(duration) = folder_duration {
                        page.model.curation.folder_duration_ms = duration;
                    }
                    install_rows(page, rows, preserve);
                    page.catalog_anchor = (page.model.active_track_id == track)
                        .then_some(anchor)
                        .flatten();
                    cx.notify();
                });
            }
        }
    }
}

fn empty_rows() -> LibraryRowsSource {
    LibraryRowsSource {
        total: 0,
        sample: None,
        read_render: None,
        read: Arc::new(|_| Ok(Vec::new())),
    }
}

pub(in crate::app_controller) fn install_rows(
    page: &mut twilight_pages::local_pages::LocalPagesView,
    rows: LibraryRowsSource,
    preserve: bool,
) {
    let selection = preserve.then(|| page.selection.clone());
    page.model.content_revision = page.model.content_revision.saturating_add(1);
    page.set_library_rows(rows);
    if let Some(mut selection) = selection {
        selection.content_revision = page.model.content_revision;
        selection.history_revision = page.model.history_revision;
        page.selection = selection;
    }
}

#[cfg(test)]
mod tests {
    use super::Latest;

    #[test]
    fn only_the_latest_queued_read_can_publish() {
        let mut loads = Latest::default();
        loads.replace(Some("first"));
        let (first, _) = loads.start().unwrap();
        loads.replace(Some("second"));
        loads.replace(Some("third"));
        assert!(loads.start().is_none());
        assert!(!loads.finish(first));
        let (third, query) = loads.start().unwrap();
        assert_eq!(query, "third");
        assert!(loads.finish(third));
        assert!(loads.start().is_none());
    }

    #[test]
    fn leaving_a_view_discards_running_and_waiting_reads() {
        let mut loads = Latest::default();
        loads.replace(Some("old view"));
        let (old, _) = loads.start().unwrap();
        loads.replace(Some("queued filter"));
        loads.replace(None);
        assert!(!loads.finish(old));
        assert!(loads.start().is_none());
    }
}
