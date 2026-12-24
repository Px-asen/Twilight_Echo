//! Bridge the unified search snapshot to the real local library page and its virtual table.
use super::*;
use twilight_core::twilight_db::collection_search::{Item, Kind};
use twilight_pages::local_pages::{AlbumSummaryItem, ArtistProfileModel, LibraryRowsSource};

#[derive(Clone, Debug)]
pub(super) struct LocalDetailTarget {
    pub(super) kind: Kind,
    pub(super) id: String,
}
pub(super) struct DetailRefresh {
    target: LocalDetailTarget,
    search: String,
    album_view: twilight_core::twilight_db::album_view::AlbumViewState,
    sort: Option<(LibrarySort, SortDirection)>,
    track: Option<String>,
}

pub(super) struct DetailProjection {
    item: Arc<Item>,
    facts: twilight_core::twilight_db::library::CollectionMemberFacts,
    view: Arc<Mutex<LibraryView>>,
    rows: LibraryRowsSource,
    track: Option<String>,
    anchor: Option<usize>,
    cover: Option<String>,
}

impl DetailRefresh {
    pub(super) fn read(self, rt: &TwilightRuntime) -> anyhow::Result<DetailProjection> {
        let (item, facts, view) = if self.target.kind == Kind::Albums {
            rt.local_album_view(&self.target.id, None, &self.search, Some(&self.album_view))
                .map(|(item, facts, view, _)| (item, facts, view))?
        } else {
            rt.local_collection_view(self.target.kind, &self.target.id, None, &self.search, self.sort)?
        };
        detail_projection(rt, self.target.kind, item, facts, view, self.track)
    }
}

fn detail_projection(
    rt: &TwilightRuntime,
    kind: Kind,
    item: Arc<Item>,
    facts: twilight_core::twilight_db::library::CollectionMemberFacts,
    view: LibraryView,
    track: Option<String>,
) -> anyhow::Result<DetailProjection> {
    let anchor = track.as_deref().and_then(|id| view.index_of_local_track(id).ok().flatten());
    let covers = CoverResolver::new(rt);
    let cover = if kind == Kind::Albums {
        item.summary["cover"].as_str().and_then(|reference| covers.resolve(Some(reference)))
    } else {
        item.summary["picUrl"].as_str().and_then(|reference| covers.search_cover(reference))
    };
    let view = Arc::new(Mutex::new(view));
    let rows = crate::library_projection::collection_row_source(view.clone(), covers, kind == Kind::Albums)?;
    Ok(DetailProjection { item, facts, view, rows, track, anchor, cover })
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
        let seen = rt.app().playback().try_snapshot();
        let request = self.search_request;
        self.start_view_play_request(request);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let events = self.event_queue.clone();
        let app = rt.app().clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let view=view()?;
                // The pages read this view too, so release it before the audio opens.
                let (rows, fence) = {
                    let view = view.lock().map_err(|_| "曲库视图不可用".to_string())?;
                    (view.query_window().clone(), view.query_fence())
                };
                let expected = seen.unwrap_or_else(|| app.playback().snapshot());
                app.playback()
                    .play_displayed_library(&expected, &rows, &fence, selected, mode, source, &cancel)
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
        let track = self.local_pages.read(cx).model.active_track_id.clone();
        let projection = detail_projection(&rt, target.kind, item, albums, view, track)?;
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
        self.install_refreshed_detail(projection, false, cx);
        self.settle_collection_place(cx);
        if remember {
            self.sync_shell_chrome(cx);
        }
        Ok(())
    }

    pub(super) fn refresh_search_library_detail(&mut self, cx: &mut Context<Self>) -> bool {
        self.refresh_search_library_detail_preserving(false, cx)
    }

    pub(super) fn refresh_search_library_detail_preserving(&mut self, preserve_selection: bool, cx: &mut Context<Self>) -> bool {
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
        let sort = match model.sort_label.as_str() {
            "名称 A-Z" => Some((LibrarySort::Title, SortDirection::Asc)),
            "名称 Z-A" => Some((LibrarySort::Title, SortDirection::Desc)),
            "艺术家" => Some((LibrarySort::Artist, SortDirection::Asc)),
            "时长" => Some((LibrarySort::Duration, SortDirection::Asc)),
            _ => None,
        };
        let request = DetailRefresh {
            target: target.clone(),
            search: model.search_query.clone(),
            album_view: model.album_view.clone(),
            sort,
            track: model.active_track_id.clone(),
        };
        self.request_library_detail_rows(request, preserve_selection, cx);
        true
    }

    pub(super) fn install_refreshed_detail(
        &mut self,
        projection: DetailProjection,
        preserve_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let DetailProjection { item, facts, view, rows, track, anchor, cover } = projection;
        let target = self
            .search_library_target
            .as_ref()
            .expect("local detail target");
        let genre_separators = self.runtime.as_ref().expect("live runtime").app().settings().snapshot().genre_separators.clone();
        let genres = facts.album_genres(&genre_separators);
        let title = item.summary["name"].as_str().unwrap_or("").to_owned();
        let count = item.members.len();
        let rating_context = (target.kind == Kind::Albums)
            .then(|| view.lock().ok().map(|v| (target.id.clone(), v.revision())))
            .flatten();
        let preserve = preserve_selection && self.library_view.as_ref()
            .and_then(|old| old.try_lock().ok().zip(view.try_lock().ok()))
            .is_some_and(|(old, new)| old.same_row_order(&new));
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
                        cover_url: cover,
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
                        cover_url: cover,
                        track_count: count,
                        album_count: facts.album_count,
                    });
                    lp.model.detail_section = LibraryDetailSection::ArtistDetail;
                }
                Kind::Playlists => unreachable!(),
            }
            local_actions_controller::install_rows(lp, rows, preserve);
            lp.catalog_anchor = (lp.model.active_track_id == track).then_some(anchor).flatten();
            cx.notify();
        });
        self.sync_artist_profile(cx);
        if let Some((album_id, revision)) = rating_context {
            self.bind_album_rating(album_id, item.clone(), revision, cx);
        }
        self.refresh_album_actions(cx);
    }
}
