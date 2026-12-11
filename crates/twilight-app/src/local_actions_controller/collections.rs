use super::*;
use twilight_core::twilight_db::collection_view::{Kind, Sort, State};
use twilight_pages::local_pages::CollectionGridModel;

impl TwilightDesktopApp {
    fn collection_kind(&self, cx: &App) -> Option<Kind> {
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
        self.local_domain.collection_generation =
            self.local_domain.collection_generation.wrapping_add(1);
        let generation = self.local_domain.collection_generation;
        let (Some(kind), Some(runtime)) = (self.collection_kind(cx), self.runtime.clone()) else {
            return false;
        };
        let search = self.local_pages.read(cx).model.search_query.clone();
        let state = State::read(runtime.app().db(), kind);
        let (state, error) = match state {
            Ok(state) => (state, None),
            Err(e) => (State::default(), Some(e.to_string())),
        };
        self.local_pages.update(cx, |p, cx| {
            p.model.collection_grid = Some(CollectionGridModel {
                kind,
                state: state.clone(),
                search: search.clone(),
                albums: vec![],
                artists: vec![],
                genres: vec![],
                loading: error.is_none(),
                error: error.clone(),
                letter_offsets: None,
            });
            cx.notify();
        });
        if error.is_some() {
            return true;
        }
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            if weak
                .update(cx, |v, _| {
                    v.local_domain.collection_generation == generation
                })
                .ok()
                != Some(true)
            {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::library_projection::collection_grid(&runtime, kind, state, search)
                })
                .await;
            let _ = weak.update(cx, |v, cx| {
                if v.local_domain.collection_generation != generation
                    || v.collection_kind(cx) != Some(kind)
                {
                    return;
                }
                v.local_pages.update(cx, |p, cx| {
                    match result {
                        Ok(model) => p.model.collection_grid = Some(model),
                        Err(e) => {
                            if let Some(model) = &mut p.model.collection_grid {
                                model.loading = false;
                                model.error = Some(e.to_string());
                            }
                        }
                    }
                    cx.notify();
                });
                v.settle_collection_place(cx);
            });
        })
        .detach();
        true
    }

    pub(super) fn change_collection_view(
        &mut self,
        sort: Option<Sort>,
        genre: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (Some(kind), Some(runtime)) = (self.collection_kind(cx), self.runtime.clone()) else {
            return;
        };
        let result = (|| -> anyhow::Result<()> {
            let mut state = State::read(runtime.app().db(), kind)?;
            if let Some(sort) = sort {
                state.sort = sort;
            }
            if let Some(genre) = genre {
                state.genre = (!genre.trim().is_empty()).then_some(genre);
            }
            state.save(runtime.app().db(), kind)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.refresh_collection_grid(cx);
            }
            Err(e) => self.report_error(format!("保存分类与排序失败：{e}"), cx),
        }
    }
}
