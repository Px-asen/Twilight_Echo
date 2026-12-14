use super::*;
use twilight_core::twilight_db::collection_view::{Kind, Sort, State};
use twilight_pages::local_pages::CollectionGridModel;

pub(super) struct Request {
    kind: Kind,
    search: String,
}

#[derive(Default)]
pub(super) struct Edits {
    albums: Edit,
    artists: Edit,
}

#[derive(Default)]
struct Edit {
    sort: Option<Sort>,
    genre: Option<String>,
}

impl Edit {
    fn apply(self, db: &twilight_core::twilight_db::TwilightDb, kind: Kind) -> anyhow::Result<()> {
        if self.sort.is_none() && self.genre.is_none() {
            return Ok(());
        }
        let mut state = State::read(db, kind)?;
        if let Some(sort) = self.sort {
            state.sort = sort;
        }
        if let Some(genre) = self.genre {
            state.genre = (!genre.trim().is_empty()).then_some(genre);
        }
        state.save(db, kind)?;
        Ok(())
    }
}

impl Edits {
    fn is_empty(&self) -> bool {
        [&self.albums, &self.artists]
            .iter()
            .all(|edit| edit.sort.is_none() && edit.genre.is_none())
    }

    fn apply(self, db: &twilight_core::twilight_db::TwilightDb) -> Option<String> {
        let albums = self.albums.apply(db, Kind::Albums);
        let artists = self.artists.apply(db, Kind::Artists);
        albums
            .err()
            .or_else(|| artists.err())
            .map(|error| error.to_string())
    }
}

impl TwilightDesktopApp {
    pub(super) fn collection_kind(&self, cx: &App) -> Option<Kind> {
        let model = &self.local_pages.read(cx).model;
        if model.route != LocalPageRoute::SongList
            || model.detail_section != LibraryDetailSection::Tracks
        {
            return None;
        }
        match model.song_display_mode {
            SongListDisplayMode::AlbumGrid => Some(Kind::Albums),
            SongListDisplayMode::ArtistGrid => Some(Kind::Artists),
            _ => None,
        }
    }

    pub(super) fn refresh_collection_grid(&mut self, cx: &mut Context<Self>) -> bool {
        let request = self
            .collection_kind(cx)
            .filter(|_| self.runtime.is_some())
            .map(|kind| {
                let search = self.local_pages.read(cx).model.search_query.clone();
                self.local_pages.update(cx, |page, cx| {
                    let model = &mut page.model.collection_grid;
                    if let Some(grid) = model.as_mut().filter(|grid| grid.kind == kind) {
                        grid.loading = true;
                        grid.error = None;
                    } else {
                        *model = Some(CollectionGridModel {
                            kind,
                            state: State::default(),
                            search: search.clone(),
                            albums: Vec::new(),
                            artists: Vec::new(),
                            genres: Vec::new(),
                            loading: true,
                            error: None,
                            letter_offsets: None,
                            artwork: Default::default(),
                            artwork_token: None,
                        });
                    }
                    cx.notify();
                });
                Request { kind, search }
            });
        let visible = request.is_some();
        self.local_domain.collection_load.replace(Some(request));
        self.start_collection_read(cx);
        visible
    }

    fn start_collection_read(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some((generation, request)) = self.local_domain.collection_load.start() else {
            return;
        };
        let edits = std::mem::take(&mut self.local_domain.collection_edits);
        if request.is_none() && edits.is_empty() {
            self.local_domain.collection_load.finish(generation);
            return;
        }
        let target = request.as_ref().map(|r| (r.kind, r.search.clone()));
        let work = gpui_tokio::Tokio::spawn_result(cx, async move {
            if request.is_some() && let Err(error) = runtime.sync_album_provider_contexts().await {
                warn!(%error, "collection provider artwork unavailable");
            }
            Ok(tokio::task::spawn_blocking(move || {
                let db = runtime.app().db();
                let edit_error = edits.apply(db);
                let result = request.map(|Request { kind, search }| {
                    let state = State::read(db, kind)?;
                    crate::library_projection::collection_grid(&runtime, kind, state, search)
                });
                (edit_error, result)
            })
            .await?)
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |app, cx| {
                let current = app.local_domain.collection_load.finish(generation);
                let (edit_error, projection) = match result {
                    Ok((error, projection)) => (error, projection),
                    Err(error) => (None, Some(Err(error))),
                };
                if let Some(error) = edit_error {
                    app.report_error(format!("保存分类与排序失败：{error}"), cx);
                }
                if current
                    && let Some(((kind, search), projection)) = target.zip(projection)
                    && app.collection_kind(cx) == Some(kind)
                    && app.local_pages.read(cx).model.search_query == search
                {
                    app.local_pages.update(cx, |page, cx| {
                        match projection {
                            Ok(model) => page.model.collection_grid = Some(model),
                            Err(error) => {
                                if let Some(grid) = &mut page.model.collection_grid {
                                    grid.loading = false;
                                    grid.error = Some(error.to_string());
                                }
                            }
                        }
                        cx.notify();
                    });
                    app.settle_collection_place(cx);
                }
                app.start_collection_read(cx);
            });
        })
        .detach();
    }

    pub(super) fn change_collection_view(
        &mut self,
        sort: Option<Sort>,
        genre: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.collection_kind(cx) else {
            return;
        };
        let edit = match kind {
            Kind::Albums => &mut self.local_domain.collection_edits.albums,
            Kind::Artists => &mut self.local_domain.collection_edits.artists,
        };
        if sort.is_some() {
            edit.sort = sort;
        }
        if genre.is_some() {
            edit.genre = genre;
        }
        self.refresh_collection_grid(cx);
    }
}
