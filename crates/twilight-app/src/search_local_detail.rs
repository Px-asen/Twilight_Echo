//! Bridge the unified search snapshot to the real local library page and its virtual table.
use super::*;
use twilight_core::twilight_db::collection_search::{Item, Kind};
use twilight_pages::local_pages::{AlbumSummaryItem, ArtistProfileModel, LibraryRowsSource};

#[derive(Clone, Debug)]
pub(super) struct LocalDetailTarget {
    pub(super) kind: Kind,
    pub(super) id: String,
}
#[derive(Clone, Debug)]
pub(super) enum HistoryEntry {
    Page(String),
    SearchResults,
    SavedPlaylist(String),
    Folder(String),
    LocalCollection(LocalDetailTarget),
    ArtistProfile {id:String, search:bool, tab:crate::artist_profile_controller::Tab},
}
impl TwilightDesktopApp {
    pub(super) fn play_displayed_library_row(
        &mut self,
        rt: Arc<TwilightRuntime>,
        view: Arc<Mutex<LibraryView>>,
        selected: Option<usize>,
        mode: PlaybackOrderMode,
        cx: &mut Context<Self>,
    ) {
        self.play_library_query(rt,move||Ok(view),selected,mode,cx)
    }

    pub(super) fn play_artist_catalog(&mut self,shuffle:bool,cx:&mut Context<Self>){
        let (Some(rt),Some(view),Some(artist))=(self.runtime.clone(),self.library_view.as_ref(),self.local_pages.read(cx).model.selected_artist.as_ref())else{return};
        let Ok(fence)=view.lock().map(|v|v.query_fence())else{return};
        let artist=artist.id.clone();
        let search=self.search_library_target.as_ref().is_some_and(|s|s.kind==Kind::Artists);
        let mode=if shuffle{PlaybackOrderMode::Shuffle}else{self.current_library_mode()};
        let service=rt.clone();
        // The artist hero targets the artist's repertoire sorted by title, independently of
        // the Songs tab's narrowed search. A double-click in that tab uses its table instead.
        self.play_library_query(rt,move||{
            let db=service.app().db();
            db.read(|c|fence.check(c)).map_err(|e|e.to_string())?;
            let v=if search{
                service.local_collection_view(Kind::Artists,&artist,Some(fence.library_revision),"",Some((LibrarySort::Title,SortDirection::Asc))).map_err(|e|e.to_string())?.2
            }else{
                LibraryView::open(db.clone(),&LibraryQuery{artist_key:Some(artist),sort:LibrarySort::Title,direction:SortDirection::Asc,..Default::default()}).map_err(|e|e.to_string())?
            };
            let current=v.query_fence();
            if current.library_revision!=fence.library_revision||current.versions!=fence.versions{return Err("曲库已变化，请刷新后重试".into())}
            Ok(Arc::new(Mutex::new(v)))
        },(!shuffle).then_some(0),mode,cx);
    }
    fn play_library_query(&mut self,rt:Arc<TwilightRuntime>,view:impl FnOnce()->Result<Arc<Mutex<LibraryView>>,String>+Send+'static,selected:Option<usize>,mode:PlaybackOrderMode,cx:&mut Context<Self>){
        if rt.app().playback().native().is_none(){self.report_error("音频引擎不可用，无法开始播放".into(),cx);return;}
        let source=if self.search_library_target.is_some(){"search"}else{"library"};
        self.cancel_search_work();
        let expected = rt.app().playback().snapshot();
        let request = self.search_request;
        self.start_view_play_request(request);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let events = self.event_queue.clone();
        let app = rt.app().clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let view=view()?;
                let view = view.lock().map_err(|_| "曲库视图不可用".to_string())?;
                app.playback()
                    .play_displayed_library(&expected, &view, selected, mode, source, &cancel)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            if result.is_ok() {
                rt.plugin_manager().set_active_playback_url(None).await;
            }
            push_event(
                &events,
                AppEvent::LocalSearchPlaybackFinished(request, result),
            );
        })
        .detach();
    }
    pub(super) fn current_history_entry(&self, cx: &Context<Self>) -> HistoryEntry {
        let local=&self.local_pages.read(cx).model;
        if self.shell.read(cx).model.active_page_id=="folders" && let Some(path)=&local.curation.active_folder{return HistoryEntry::Folder(path.clone());}
        if local.route==LocalPageRoute::SongList && local.detail_section==LibraryDetailSection::PlaylistDetail && let Some(p)=&local.selected_playlist{
            return HistoryEntry::SavedPlaylist(p.id.clone());
        }
        if !self.is_tour_mode&&self.artist_profile.read(cx).active()&&local.route==LocalPageRoute::SongList&&matches!(local.detail_section,LibraryDetailSection::ArtistDetail|LibraryDetailSection::ArtistIdentity)&&let Some(a)=&local.selected_artist{return HistoryEntry::ArtistProfile{id:a.id.clone(),search:self.search_library_target.as_ref().is_some_and(|t|t.kind==Kind::Artists),tab:self.artist_profile.read(cx).tab()};}
        if let Some(target) = &self.search_library_target {
            return HistoryEntry::LocalCollection(target.clone());
        }
        if self.shell.read(cx).model.active_page_id == "search" && (self.search_collections.is_some() || self.search_song_page.is_some())
        {
            return HistoryEntry::SearchResults;
        }
        HistoryEntry::Page(self.shell.read(cx).model.active_page_id.clone())
    }
    pub(super) fn visit_history(&mut self, entry: HistoryEntry, forward:bool, cx: &mut Context<Self>) {
        if let Ok(mut shared)=self.shared.lock() {shared.history_motion=(shared.history_motion.0.wrapping_add(1),forward);}
        match entry {
            HistoryEntry::Page(id) => self.navigate_to_page(&id, cx),
            HistoryEntry::Folder(path)=>self.open_history_folder(Some(path),false,cx),
            HistoryEntry::SavedPlaylist(id)=>{
                self.navigate_page_root("playlists",true,cx);
                self.open_saved_playlist(id,false,cx);
            }
            HistoryEntry::SearchResults => {
                if self.search_song_page.is_some() {
                    // The library opens on a separate route. Its Back/Forward
                    // history must not pop a nested, still-live search detail.
                    self.navigate_page_root("search", false, cx);
                } else if self.search_collections.is_some() {
                    self.navigate_page_root("search", false, cx);
                    self.restore_collection_results(cx);
                } else {
                    self.navigate_to_page("search", cx);
                }
            }
            HistoryEntry::ArtistProfile{id,search,tab}=>{
                if search{if let Err(e)=self.enter_search_library_detail(LocalDetailTarget{kind:Kind::Artists,id},None,false,cx){self.report_error(e.to_string(),cx);return}}else{self.open_artist_from_grid(id,false,cx)}
                self.set_artist_tab(tab,cx);
            }
            HistoryEntry::LocalCollection(target) => {
                if let Err(e) = self.enter_search_library_detail(target, None, false, cx) {
                    self.report_error(e.to_string(), cx);
                } else {
                    self.sync_shell_chrome(cx);
                }
            }
        }
    }

    pub(super) fn enter_search_library_detail(
        &mut self,
        target: LocalDetailTarget,
        expected: Option<i64>,
        remember: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let rt = self
            .runtime
            .clone()
            .ok_or_else(|| anyhow::anyhow!("曲库不可用"))?;
        let mut target = target;
        let place=if target.kind==Kind::Albums{local_actions_controller::CollectionPlace::Album(target.id.clone())}else{local_actions_controller::CollectionPlace::Artist(target.id.clone())};
        let query=self.saved_collection_query(&place);
        let (item, albums, view, album_view) = if target.kind == Kind::Albums {
            let (item, facts, view, state) = rt.local_album_view(&target.id, expected, &query, None)?;
            target.id = item.summary["id"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("专辑身份无效"))?
                .into();
            (item, facts, view, state)
        } else {
            let (item, facts, view) =
                rt.local_collection_view(target.kind, &target.id, expected, &query, None)?;
            (item, facts, view, Default::default())
        };
        let view = Arc::new(Mutex::new(view));
        let source = crate::library_projection::collection_row_source(
            view.clone(),
            CoverResolver::new(&rt),
            target.kind == Kind::Albums,
        )?;
        if remember {
            self.history_back.push(HistoryEntry::SearchResults);
            self.history_forward.clear();
        }
        self.navigate_page_root(target.kind.as_str(), false, cx);
        self.search_library_target = Some(target);
        self.prepare_collection_place(place,cx);
        self.local_pages.update(cx, |lp, _| {
            lp.model.album_view = album_view;
            lp.people_search=None;
            lp.model.sort_label = "曲目顺序".into();
        });
        self.install_search_library_view(&item, albums, view, source, cx);
        self.settle_collection_place(cx);
        if remember {
            self.sync_shell_chrome(cx);
        }
        Ok(())
    }

    pub(super) fn refresh_search_library_detail(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.search_library_target.as_ref() else {
            return false;
        };
        let model = &self.local_pages.read(cx).model;
        let detail = match target.kind {
            Kind::Albums => LibraryDetailSection::AlbumDetail,
            Kind::Artists => LibraryDetailSection::ArtistDetail,
            Kind::Playlists => return false,
        };
        if model.detail_section == LibraryDetailSection::ArtistIdentity {
            return true;
        }
        if model.route != LocalPageRoute::SongList || model.detail_section != detail {
            self.search_library_target = None;
            return false;
        }
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        let sort = match model.sort_label.as_str() {
            "名称 A-Z" => Some((LibrarySort::Title, SortDirection::Asc)),
            "名称 Z-A" => Some((LibrarySort::Title, SortDirection::Desc)),
            "艺术家" => Some((LibrarySort::Artist, SortDirection::Asc)),
            "时长" => Some((LibrarySort::Duration, SortDirection::Asc)),
            _ => None,
        };
        let result = if target.kind == Kind::Albums {
            rt.local_album_view(
                &target.id,
                None,
                &model.search_query,
                Some(&model.album_view),
            )
            .map(|(i, f, v, _)| (i, f, v))
        } else {
            rt.local_collection_view(target.kind, &target.id, None, &model.search_query, sort)
        }
        .map_err(anyhow::Error::from)
        .and_then(|(item, albums, v)| {
            let view = Arc::new(Mutex::new(v));
            let source = crate::library_projection::collection_row_source(
                view.clone(),
                CoverResolver::new(&rt),
                target.kind == Kind::Albums,
            )?;
            Ok((item, albums, view, source))
        });
        match result {
            Ok((item, albums, view, source)) => {
                self.install_search_library_view(&item, albums, view, source, cx)
            }
            Err(error) => {
                self.leave_album_rating(cx);
                self.library_view = None;
                self.local_pages.update(cx, |page, cx| {
                    page.model.content_revision = page.model.content_revision.saturating_add(1);
                    page.set_library_rows(LibraryRowsSource {
                        total: 0,
                        sample: None,
                        read_render: None,
                        read: Arc::new(|_| Ok(Vec::new())),
                    });
                    cx.notify();
                });
                self.refresh_album_actions(cx);
                self.report_error(error.to_string(), cx);
            }
        }
        true
    }

    fn install_search_library_view(
        &mut self,
        item: &Arc<Item>,
        facts: twilight_core::twilight_db::library::CollectionMemberFacts,
        view: Arc<Mutex<LibraryView>>,
        source: LibraryRowsSource,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .search_library_target
            .as_ref()
            .expect("local detail target");
        let covers = CoverResolver::new(self.runtime.as_ref().expect("live runtime"));
        let genre_separators = self.runtime.as_ref().expect("live runtime").app().settings().snapshot().genre_separators.clone();
        let genres = facts.album_genres(&genre_separators);
        let title = item.summary["name"].as_str().unwrap_or("").to_owned();
        let count = item.members.len();
        let rating_context = (target.kind == Kind::Albums)
            .then(|| view.lock().ok().map(|v| (target.id.clone(), v.revision())))
            .flatten();
        let anchor=self.local_pages.read(cx).model.active_track_id.as_deref().and_then(|id|view.lock().ok()?.index_of_local_track(id).ok().flatten());
        self.library_view = Some(view);
        self.local_pages.update(cx, |lp, cx| {
            lp.model.route = LocalPageRoute::SongList;
            lp.model.song_display_mode = SongListDisplayMode::Table;
            match target.kind {
                Kind::Albums => {
                    lp.model.album_detail_facts =
                        Some(twilight_pages::local_pages::AlbumDetailFacts {
                            duration_sec: facts.duration_sec,
                            formats: facts.formats,
                            quality_label: facts.quality_label,
                            genres,
                            genre_separators,
                        });
                    lp.model.selected_album = Some(AlbumSummaryItem {
                        id: target.id.clone(),
                        title,
                        artist: item.summary["artist"].as_str().unwrap_or("").into(),
                        release_date: facts.release_date,
                        track_count: count,
                        cover_url: item.summary["cover"]
                            .as_str()
                            .and_then(|h| covers.resolve(Some(h))),
                        genre: facts.album_genre,
                        rating: 0,
                        compilation: item.summary["compilation"].as_bool().unwrap_or(false),
                    });
                    lp.model.detail_section = LibraryDetailSection::AlbumDetail;
                }
                Kind::Artists => {
                    lp.model.selected_artist = Some(ArtistProfileModel {
                        id: target.id.clone(),
                        name: title,
                        aliases: vec![],
                        bio: String::new(),
                        cover_url: item.summary["picUrl"]
                            .as_str()
                            .and_then(|h| covers.search_cover(h)),
                        track_count: count,
                        album_count: facts.album_count,
                    });
                    lp.model.detail_section = LibraryDetailSection::ArtistDetail;
                }
                Kind::Playlists => unreachable!(),
            }
            lp.model.content_revision = lp.model.content_revision.saturating_add(1);
            lp.set_library_rows(source);
            lp.catalog_anchor=anchor;
            cx.notify();
        });
        self.sync_artist_profile(cx);
        if let Some((album_id, revision)) = rating_context {
            self.bind_album_rating(album_id, item.clone(), revision, cx);
        }
        self.refresh_album_actions(cx);
    }
}
