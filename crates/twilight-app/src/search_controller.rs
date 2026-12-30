use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "search_metadata.rs"]
pub(super) mod metadata;
#[path = "search_selection.rs"]
mod selection;

impl TwilightDesktopApp {
    pub(super) fn sync_search_playlist_capability(&mut self,cx:&Context<Self>){
        let accounts=self.provider_accounts.read(cx);
        let ncm=accounts.ncm_logged_in() && self.runtime.as_ref().is_some_and(|rt|{
            let album_provider=self.search_detail.as_ref().filter(|d|d.item["kind"]=="albums").and_then(|d|d.item["providerId"].as_str());
            album_provider.map_or_else(||accounts.resolved_search_provider_is_ncm(&rt.app().settings().snapshot().streaming_active_provider),|id|id=="ncm")
        });
        if let Ok(mut s)=self.shared.lock(){s.streaming.search_status.can_manage_ncm_playlists=ncm;}
    }
    pub(super) fn open_search_playlist_editor(&mut self, w:&mut Window,cx:&mut Context<Self>) {
        self.sync_search_playlist_capability(cx);
        let Some(page)=self.search_song_page.as_ref() else{return;};
        let tracks={let Ok(s)=self.shared.lock()else{return;};let m=&s.streaming;
            if s.active_page_id!="search" || !m.search_status.can_manage_ncm_playlists || m.search_loading || m.search_status.busy {return;}
            m.search_tracks.iter().filter(|r|m.selected_track_ids.contains(&r.id)).filter_map(|r|page.row(&r.id).map(|v|v.track.clone())).collect::<Vec<_>>()
        };
        if tracks.is_empty(){return;}
        let rt=self.runtime.clone();let events=self.event_queue.clone();
        let editor=cx.new(|_|crate::provider_library::Library::new(rt,Arc::new(move|s|push_event(&events,AppEvent::ProviderLibrary(s)))));
        editor.update(cx,|v,cx|v.open_search_editor(tracks,w,cx));
        if let Ok(mut s)=self.shared.lock(){s.search_playlist_editor=Some(editor);}
        cx.notify();
    }
    pub(super) fn cancel_search_work(&mut self) {
        self.search_removal_hidden=None;
        if let Some(cancel) = self.search_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.search_request += 1;
        self.local_domain.analytics_artist_request=None;
        if let Ok(mut state) = self.shared.lock() {
            state.streaming.search_loading = false;
            state.streaming.search_status.busy = false;
            state.streaming.search_status.pending_open_mv = None;
        }
    }
    pub(super) fn start_search_page(&mut self, debounce: bool, cx: &mut Context<Self>) {
        self.search_metadata_origins.clear();
        self.cancel_search_work();
        let request = self.search_request;
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let (query, source, offset, kind) = {
            let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut state.streaming;
            m.search_status.native = true;
            m.search_status.double_click_to_play =
                runtime.app().settings().snapshot().track_activation_mode
                    == twilight_core::TrackActivationMode::DoubleClick;
            selection::begin(m);
            m.search_total = 0;
            m.search_has_more = false;
            m.search_tracks.clear();
            m.search_status.metadata_links.clear();
            m.search_status.display_offset = m.search_status.offset;
            m.search_error = None;
            m.search_status.action_error = None;
            m.search_status.notice = None;
            m.search_status.warnings.clear();
            m.search_loading = !m.search_query.trim().is_empty();
            m.search_status.detail = None;
            m.search_status.total_unknown = false;
            m.search_status.collections.clear();
            (
                m.search_query.clone(),
                m.search_source_filter.clone(),
                m.search_status.offset,
                m.search_kind,
            )
        };
        self.search_song_page = None;
        self.search_detail = None;
        self.search_detail_offsets.clear();
        self.search_collections = None;
        self.sync_shell_chrome(cx);
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            if debounce && !query.trim().is_empty() {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let result =
                crate::search_page::search(runtime, query, source, offset, kind, cancel.clone())
                    .await
                    .map_err(|e| crate::search_page::format_failure(&e.to_string()));
            if !cancel.load(Ordering::Acquire) {
                push_event(&events, AppEvent::StreamingSearchFinished(request, result));
            }
        })
        .detach();
    }
    pub(super) fn finish_search_page(
        &mut self,
        request: u64,
        result: Result<crate::search_page::Page, String>,
        cx: &mut Context<Self>,
    ) {
        if request != self.search_request {
            return;
        }
        let from_artist=self.local_domain.analytics_artist_request.take()==Some(request);
        let mut artist_target=None;
        let mut reload_last_page = false;
        if let Ok(mut state) = self.shared.lock() {
            let m = &mut state.streaming;
            m.search_loading = false;
            match result {
                Ok(mut page) => {
                    if let Some((id, hidden))=self.search_removal_hidden.take() && id==request {super::search_removal::hide_removed(&mut page,&hidden); }
                    if m.search_status.offset > 0 && m.search_status.offset >= page.total {
                        m.search_status.offset = page.total.saturating_sub(1) / 30 * 30;
                        m.search_status.display_offset = m.search_status.offset;
                        reload_last_page = page.total != 0;
                    }
                    m.search_total = page.total;
                    m.search_has_more = page.has_more;
                    m.search_tracks = page.rows;
                    selection::prune(m);
                    m.search_status.metadata_links = page.metadata_links;
                    if from_artist {
                        let normalize=|s:&str|s.split_whitespace().collect::<String>().to_lowercase();
                        artist_target=page.collection_rows.iter().find(|r|normalize(&r.title)==normalize(&m.search_query)).map(|r|r.key.clone());
                    }
                    m.search_status.collections = page.collection_rows;
                    if let Some(choices) = page.sources {
                        m.search_status.sources = choices
                            .iter()
                            .map(|c| (c.id.clone(), c.name.clone()))
                            .collect();
                        m.search_status.source_icons = choices.iter().map(|c|(c.id.clone(),c.icon.clone())).collect();
                        m.search_status.unavailable_sources = choices
                            .iter()
                            .filter(|c| !c.available)
                            .map(|c| c.id.clone())
                            .collect();
                        self.search_sources = choices;
                    }
                    if let Some(choice) = self
                        .search_sources
                        .iter()
                        .find(|c| c.id == m.search_source_filter)
                    {
                        m.search_status.available_kinds.clone_from(&choice.kinds);
                    }
                    m.search_status.warnings = page.warnings;
                    self.search_song_page = page.songs;
                    self.search_collections = page.collections;
                }
                Err(error) => {
                    m.search_error = Some(error);
                    m.search_tracks.clear();
                    selection::reset(m);
                    m.search_total = 0;
                    m.search_has_more = false;
                }
            }
        }
        if let Some(key)=artist_target {self.open_search_collection(&key,0,cx);return;}
        if reload_last_page {
            self.start_search_page(false, cx);
        }
        cx.notify();
    }
    pub(super) fn finish_search_command(
        &mut self,
        request: u64,
        favorites_changed: bool,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        if request != self.search_request {
            if let Ok(mut state) = self.shared.lock()
                && state
                    .streaming
                    .search_status
                    .pending_open_mv
                    .as_ref()
                    .is_some_and(|(req, _)| *req == request)
            {
                state.streaming.search_status.pending_open_mv = None;
            }
            return;
        }
        let message = result.as_ref().ok().filter(|s|!s.is_empty()).cloned();
        let pending_mv = self
            .shared
            .lock()
            .ok()
            .and_then(|mut state| state.streaming.search_status.pending_open_mv.take())
            .and_then(|(req, id)| (result.is_ok() && req == request).then_some(id));
        self.sync_search_downloads();
        if favorites_changed && result.is_ok() {
            if let Some(detail) = self.search_detail.clone() {
                self.open_search_collection(
                    &crate::search_page::collection_key(&detail.item),
                    detail.offset,
                    cx,
                );
            } else {
                self.start_search_page(false, cx);
            }
            self.refresh_library(cx);
        }
        if let Ok(mut state) = self.shared.lock() {
            state.streaming.search_status.busy = false;
            state.streaming.search_status.notice = message;
            state.streaming.search_status.action_error = result.as_ref().err().map(|err|crate::provider_message::display(err));
            if state
                .streaming
                .search_status
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("下载"))
            {
                state.streaming.search_status.downloads_panel_open = true;
            }
        }
        if let Some(track_id) = pending_mv {
            self.show_provider_movie(&track_id, cx);
        }
        cx.notify();
    }
    pub(super) fn handle_search_action(
        &mut self,
        action: &StreamingAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut search = false;
        let mut debounce = false;
        match action {
            StreamingAction::UpdateSearchQuery(query) | StreamingAction::SubmitSearch(query) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_query = query.clone();
                    state.streaming.search_status.offset = 0;
                    state.streaming.active_tab = StreamingTab::Search;
                    state.active_page_id = "search".into();
                }
                search = true;
                debounce = matches!(action, StreamingAction::UpdateSearchQuery(_));
            }
            StreamingAction::SetSearchSource(source) => {
                if let Ok(mut state) = self.shared.lock() {
                    let Some(choice) = self
                        .search_sources
                        .iter()
                        .find(|c| &c.id == source && c.available)
                    else {
                        return true;
                    };
                    let m = &mut state.streaming;
                    if !choice.kinds.contains(&m.search_kind) {
                        m.search_kind = choice.kinds[0];
                    }
                    m.search_status.available_kinds.clone_from(&choice.kinds);
                    m.search_source_filter.clone_from(source);
                    state.streaming.search_status.offset = 0;
                    state.streaming.search_status.source_open = false;
                }
                search = true;
            }
            StreamingAction::SetSearchKind(kind) => {
                if let Ok(mut state) = self.shared.lock() {
                    let allowed = &state.streaming.search_status.available_kinds;
                    if !allowed.is_empty() && !allowed.contains(kind) {
                        return true;
                    }
                    state.streaming.search_kind = *kind;
                    state.streaming.search_status.offset = 0;
                }
                search = true;
            }
            StreamingAction::ToggleSearchSource(open) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.source_open = *open;
                }
            }
            StreamingAction::RetrySearch => {
                let detail = self.shared.lock().ok().and_then(|s| {
                    s.streaming
                        .search_status
                        .detail
                        .as_ref()
                        .map(|i| (i.key.clone(), s.streaming.search_status.offset))
                });
                if detail.is_some() && self.local_collection_changed() {
                    self.restore_collection_results(cx);
                    return true;
                }
                if let Some((key, offset)) = detail {
                    self.open_search_collection(&key, offset, cx);
                    return true;
                }
                search = true;
            }
            StreamingAction::OpenAlbum(key)
            | StreamingAction::OpenArtist(key)
            | StreamingAction::OpenPlaylist(key)
                if self.search_collections.is_some() =>
            {
                self.open_search_collection(key, 0, cx);
                return true;
            }
            StreamingAction::CloseDetail if !self.search_metadata_origins.is_empty() => {
                self.restore_search_metadata_origin(cx);
                return true;
            }
            StreamingAction::CloseDetail if self.search_collections.is_some() => {
                self.restore_collection_results(cx);
                return true;
            }
            StreamingAction::CancelSearch => {
                if !self.search_metadata_origins.is_empty() {
                    self.restore_search_metadata_origin(cx);
                } else if self.shared.lock().is_ok_and(|s| {
                    s.streaming.search_loading && s.streaming.search_status.detail.is_some()
                }) {
                    self.restore_collection_results(cx);
                } else {
                    self.cancel_search_work();
                }
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.notice = Some("已取消".into());
                }
            }
            StreamingAction::LoadMoreSearch | StreamingAction::PreviousSearchPage => {
                if self.shared.lock().is_ok_and(|s| {
                    s.streaming.search_loading
                        || s.streaming.search_status.busy
                        || s.streaming.search_error.is_some()
                }) {
                    return true;
                }
                if let Some(detail) = self.search_detail.clone() {
                    let offset = if matches!(action, StreamingAction::PreviousSearchPage) {
                        let index = self
                            .search_detail_offsets
                            .iter()
                            .position(|o| *o == detail.offset)
                            .unwrap_or(0);
                        self.search_detail_offsets[index.saturating_sub(1)]
                    } else {
                        let Some(next) = detail.next_offset else {
                            return true;
                        };
                        next
                    };
                    if offset != detail.offset {
                        self.open_search_collection(
                            &crate::search_page::collection_key(&detail.item),
                            offset,
                            cx,
                        );
                    }
                    return true;
                }
                if let Ok(mut state) = self.shared.lock() {
                    let m = &mut state.streaming;
                    if m.search_loading || m.search_status.busy {
                        return true;
                    }
                    if matches!(action, StreamingAction::PreviousSearchPage) {
                        m.search_status.offset = m.search_status.offset.saturating_sub(30);
                    } else if m.search_has_more {
                        m.search_status.offset += 30;
                    } else {
                        return true;
                    }
                }
                search = true;
            }
            StreamingAction::SearchTrackClick{row,track_id,count,control,shift} => {
                let play=self.shared.lock().is_ok_and(|mut state|selection::click(&mut state.streaming,*row,track_id,*count,*control,*shift));
                if play {self.start_search_command(StreamingAction::PlayTrack{row:*row,track_id:track_id.clone(),context_key:"search".into()},cx);}
            }
            StreamingAction::SelectSearchPage => {
                if let Ok(mut state)=self.shared.lock(){let m=&mut state.streaming;
                    if !m.search_loading && !m.search_status.busy {m.selected_track_ids=m.search_tracks.iter().map(|r|r.id.clone()).collect();m.search_status.selection_anchor=(!m.search_tracks.is_empty()).then_some(0);}
                }
            }
            StreamingAction::ToggleSelectTrack(id) => {
                if let Ok(mut state) = self.shared.lock() {
                    if let Some(index)=state.streaming.search_tracks.iter().position(|t|t.id==*id){selection::toggle(&mut state.streaming,index);}
                }
            }
            StreamingAction::ClearSelection => {
                if let Ok(mut state) = self.shared.lock() {
                    selection::reset(&mut state.streaming);
                }
            }
            StreamingAction::PlayTrack { context_key, .. } if context_key == "search" => {
                if let Ok(mut state) = self.shared.lock() {selection::reset(&mut state.streaming);}
                self.start_search_command(action.clone(), cx)
            }
            StreamingAction::EnqueueTrack(_)
            | StreamingAction::ToggleLikeTrack(_)
            | StreamingAction::BatchFavoriteSelected
            | StreamingAction::PlayNextTrack(_)
            | StreamingAction::LikeProviderTrack(_)
            | StreamingAction::AddTracksToPlaylist { .. }
            | StreamingAction::AddTracksToProviderPlaylist { .. }
            | StreamingAction::AddTracksToAggregate { .. }
            | StreamingAction::DownloadTrackWithQuality { .. }
            | StreamingAction::OpenMv(_) => {
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.streaming.active_tab == StreamingTab::Search)
                {
                    self.start_search_command(action.clone(), cx);
                } else {
                    return false;
                }
            }
            StreamingAction::CopyTrackNames(ids) => {
                let text = self
                    .shared
                    .lock()
                    .ok()
                    .map(|s| {
                        ids.iter()
                            .filter_map(|id| s.streaming.search_tracks.iter().find(|t| &t.id == id))
                            .map(|t| {
                                if t.artist.trim().is_empty() {
                                    t.title.clone()
                                } else {
                                    format!("{} - {}", t.title, t.artist)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                if !text.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    if let Ok(mut state) = self.shared.lock() {
                        state.streaming.search_status.notice = Some("已复制歌曲名和作者".into());
                    }
                }
            }
            StreamingAction::OpenTrackContextMenu {
                row,
                track_id,
                pos_x,
                pos_y,
            } => {
                let playlists = self.runtime.as_ref().and_then(|rt| {
                    twilight_core::twilight_db::personal::list_playlists(rt.app().db()).ok()
                });
                let provider_playlists = self.provider_library.read(cx).owned_playlists_summary();
                if let Ok(mut state) = self.shared.lock() {
                    let m = &mut state.streaming;
                    let ids = if m.selected_track_ids.contains(track_id)
                        && !m.selected_track_ids.is_empty()
                    {
                        m.selected_track_ids.iter().cloned().collect::<Vec<_>>()
                    } else {
                        vec![track_id.clone()]
                    };
                    let has_local = ids.iter().any(|id| {
                        m.search_tracks
                            .iter()
                            .find(|t| &t.id == id)
                            .is_some_and(|t| t.source_label.as_deref() == Some("本地音乐"))
                    });
                    let row_item = m.search_tracks.get(*row);
                    let can_download = row_item.is_some_and(|t| t.downloadable);
                    let has_mv = row_item.is_some_and(|t| t.mv_id.is_some());
                    let can_like_provider = self.search_song_page.as_ref().is_some_and(|page| {
                        ids.iter().any(|id| {
                            page.row(id).is_some_and(|v| !v.local && v.source != "network")
                        })
                    });
                    let st = &mut m.search_status;
                    st.context_menu_row = Some(*row);
                    st.context_menu_pos = Some([*pos_x, *pos_y]);
                    st.context_menu_track_ids = ids;
                    st.context_menu_has_local = has_local;
                    st.context_menu_can_download = can_download;
                    st.context_menu_has_mv = has_mv;
                    st.context_menu_can_like_provider = can_like_provider;
                    st.context_menu_local_playlists.clear();
                    st.context_menu_aggregate_playlists.clear();
                    if let Some(pls) = playlists {
                        for p in pls {
                            if p.kind == "aggregate" {
                                st.context_menu_aggregate_playlists.push((p.id, p.name));
                            } else if p.kind == "manual" && !p.is_favorites_backing {
                                st.context_menu_local_playlists.push((p.id, p.name));
                            }
                        }
                    }
                    st.context_menu_provider_playlists = provider_playlists;
                }
            }
            StreamingAction::CloseTrackContextMenu => {
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.context_menu_row = None;
                    state.streaming.search_status.context_menu_pos = None;
                    state.streaming.search_status.context_menu_track_ids.clear();
                }
            }
            StreamingAction::OpenTrackArtist {
                track_id,
                artist_id,
                artist_name,
            } => {
                self.open_search_metadata(track_id, false, artist_id.as_deref(), artist_name, cx);
                return true;
            }
            StreamingAction::OpenTrackAlbum {
                track_id,
                album_name,
                ..
            } => {
                self.open_search_metadata(track_id, true, None, album_name, cx);
                return true;
            }
            StreamingAction::OpenTrackInfo(track_id) => {
                self.open_search_track_info_dialog(track_id, cx);
                return true;
            }
            StreamingAction::OpenDownloadsPanel => {
                self.sync_search_downloads();
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.downloads_panel_open = true;
                }
            }
            StreamingAction::CloseDownloadsPanel => {
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.downloads_panel_open = false;
                }
            }
            StreamingAction::RetryDownloadTask(id)
            | StreamingAction::CancelDownloadTask(id)
            | StreamingAction::PlayDownloadedTask(id)
            | StreamingAction::AddDownloadedToLibrary(id)
            | StreamingAction::RevealDownloadedTask(id) => {
                self.handle_search_download_command(action.clone(), id, cx);
            }
            _ => return false,
        }
        if search {
            self.start_search_page(debounce, cx);
        }
        cx.notify();
        true
    }
    fn local_collection_changed(&self) -> bool {
        self.runtime
            .as_ref()
            .zip(self.search_collections.as_ref())
            .is_some_and(|(runtime, page)| {
                page.local.as_ref().is_some_and(|snapshot| {
                    twilight_core::twilight_db::collection_search::confirm(
                        runtime.app().db(),
                        page.request.kind,
                        snapshot.revision,
                    )
                    .is_err()
                })
            })
    }

    /// Detail navigation owns its own cursor. Back restores the original search page without a
    /// network round trip (including a page reached before a provider detail failed).
    pub(super) fn restore_collection_results(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.search_collections.clone() else {
            return;
        };
        if self.local_collection_changed() {
            if let Ok(mut state) = self.shared.lock() {
                state.streaming.search_status.offset = page.request.offset;
            }
            self.start_search_page(false, cx);
            return;
        }
        self.cancel_search_work();
        self.search_detail = None;
        self.search_detail_offsets.clear();
        self.search_song_page = None;
        if let Ok(mut state) = self.shared.lock() {
            let m = &mut state.streaming;
            m.search_error = None;
            m.search_status.action_error = None;
            m.search_status.notice = None;
            m.search_status.detail = None;
            m.search_status.offset = page.request.offset;
            m.search_status.display_offset = page.request.offset;
            m.search_status.total_unknown = false;
            m.search_total = page.total;
            m.search_has_more = page.has_more;
            m.search_status.warnings = page
                .warnings
                .iter()
                .map(|e| crate::search_page::format_failure(e))
                .collect();
            m.search_tracks.clear();
            selection::reset(m);
        }
        self.sync_search_playlist_capability(cx);
        cx.notify();
    }

    pub(super) fn open_search_collection(&mut self, key: &str, offset: usize, cx: &mut Context<Self>) {
        let Some(page) = self.search_collections.clone() else {
            return;
        };
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some(item) = page
            .items
            .iter()
            .find(|v| crate::search_page::collection_key(v) == key)
        else {
            return;
        };
        if item["providerId"] == "local"
            && page.request.kind != twilight_core::twilight_db::collection_search::Kind::Playlists
        {
            let target = LocalDetailTarget {
                kind: page.request.kind,
                id: item["id"].as_str().unwrap_or_default().to_string(),
            };
            let expected = page.local.as_ref().map(|p| p.revision);
            if let Err(error) = self.enter_search_library_detail(target, expected, true, cx) {
                if self.local_collection_changed() {
                    self.restore_collection_results(cx);
                }
                if let Ok(mut state) = self.shared.lock() {
                    state.streaming.search_status.action_error = Some(error.to_string());
                }
                cx.notify();
            }
            return;
        }
        let cached = self
            .search_detail
            .as_ref()
            .filter(|d| crate::search_page::collection_key(&d.item) == key)
            .and_then(|d| d.provider_tracks.clone());
        if self
            .search_detail
            .as_ref()
            .is_none_or(|d| crate::search_page::collection_key(&d.item) != key)
        {
            self.search_detail_offsets.clear();
        }
        if !self.search_detail_offsets.contains(&offset) {
            self.search_detail_offsets.push(offset);
        }
        self.cancel_search_work();
        let request = self.search_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        self.search_song_page = None;
        if let Ok(mut state) = self.shared.lock() {
            let m = &mut state.streaming;
            m.search_status.detail = Some(crate::search_page::collection_row(
                item,
                &crate::library_projection::CoverResolver::new(&runtime),
            ));
            m.search_status.offset = offset;
            m.search_status.display_offset = 0;
            m.search_status.total_unknown = true;
            m.search_total = 0;
            m.search_has_more = false;
            m.search_status.notice = None;
            m.search_status.warnings.clear();
            m.search_loading = true;
            m.search_error = None;
            m.search_status.action_error = None;
            m.search_tracks.clear();
            selection::reset(m);
        }
        let key = key.to_owned();
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = async {
                let detail = runtime
                    .open_collection(page, &key, offset, cached, cancel.clone())
                    .await?;
                let rows = crate::search_page::song_rows(&runtime, &detail.songs, false)?;
                let links = crate::search_page::metadata_links(&runtime, &detail.songs).await;
                Ok::<_, twilight_core::CoreError>((detail, rows, links))
            }
            .await
            .map_err(|e| crate::search_page::format_failure(&e.to_string()));
            if !cancel.load(Ordering::Acquire) {
                push_event(&events, AppEvent::StreamingDetailFinished(request, result));
            }
        })
        .detach();
    }
    pub(super) fn finish_search_detail(
        &mut self,
        request: u64,
        result: Result<
            (
                twilight_core::CollectionDetail,
                Vec<twilight_shell::hub_pages::StreamingTrackItem>,
                crate::search_page::MetadataLinks,
            ),
            String,
        >,
        cx: &mut Context<Self>,
    ) {
        if request != self.search_request {
            return;
        }
        if let Ok(mut state) = self.shared.lock() {
            let m = &mut state.streaming;
            m.search_loading = false;
            match result {
                Ok((detail, rows, links)) => {
                    m.search_total = detail.total;
                    m.search_status.display_offset = detail.display_offset;
                    m.search_status.total_unknown = !detail.total_known;
                    m.search_has_more = detail.songs.has_more;
                    m.search_tracks = rows;
                    m.search_status.metadata_links = links;
                    self.search_song_page = Some(detail.songs.clone());
                    self.search_detail = Some(Arc::new(detail));
                }
                Err(error) => {
                    m.search_error = Some(error);
                    m.search_has_more = false;
                }
            }
        }
        self.sync_search_playlist_capability(cx);
        cx.notify();
    }
    fn start_search_command(&mut self, action: StreamingAction, cx: &mut Context<Self>) {
        let Some(page) = self.search_song_page.clone() else {
            return;
        };
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let (keys, favorite) = {
            let state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &state.streaming;
            if m.search_status.busy || m.search_loading {
                return;
            }
            match &action {
                StreamingAction::PlayTrack { track_id, .. }
                | StreamingAction::EnqueueTrack(track_id)
                | StreamingAction::PlayNextTrack(track_id)
                | StreamingAction::OpenMv(track_id)
                | StreamingAction::DownloadTrackWithQuality { track_id, .. } => {
                    (vec![track_id.clone()], false)
                }
                StreamingAction::ToggleLikeTrack(id) => (
                    vec![id.clone()],
                    !m.search_tracks
                        .iter()
                        .find(|t| &t.id == id)
                        .is_some_and(|t| t.liked),
                ),
                StreamingAction::LikeProviderTrack(ids) => {
                    let all_liked = ids.iter().all(|id| {
                        m.search_tracks
                            .iter()
                            .find(|t| &t.id == id)
                            .is_some_and(|t| t.liked)
                    });
                    (ids.clone(), !all_liked)
                }
                StreamingAction::AddTracksToPlaylist { track_ids, .. }
                | StreamingAction::AddTracksToProviderPlaylist { track_ids, .. }
                | StreamingAction::AddTracksToAggregate { track_ids, .. } => {
                    (track_ids.clone(), false)
                }
                StreamingAction::BatchFavoriteSelected => (
                    m.selected_track_ids.iter().cloned().collect(),
                    !m.search_tracks
                        .iter()
                        .filter(|t| m.selected_track_ids.contains(&t.id))
                        .all(|t| t.liked),
                ),
                _ => return,
            }
        };
        if keys.is_empty() {
            return;
        }
        if matches!(&action,StreamingAction::AddTracksToPlaylist{playlist_id:None,new_name:None,..}) {
            let tracks=keys.iter().map(|k|page.row_or_source(k).map(|r|r.track.clone())).collect::<Option<Vec<_>>>();
            if let Some(rows)=tracks {self.open_playlist_picker(crate::playlist_picker::Input::Tracks(rows),cx)}
            else { self.report_error("搜索结果已变化，请重新选择".into(),cx); }
            return;
        }
        self.cancel_search_work();
        let request = self.search_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let mv_raw_track_id = if matches!(action, StreamingAction::OpenMv(_)) {
            page.row(&keys[0])
                .and_then(|v| v.track["id"].as_str())
                .map(ToOwned::to_owned)
        } else {
            None
        };
        if let Ok(mut state) = self.shared.lock() {
            state.streaming.search_status.busy = true;
            state.streaming.search_status.action_error = None;
            state.streaming.search_status.notice = None;
            state.streaming.search_status.pending_open_mv =
                mv_raw_track_id.map(|id| (request, id));
        }
        let detail=self.search_detail.clone().filter(|d|d.item["providerId"]!="local");
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let favorites_changed = matches!(
                action,
                StreamingAction::ToggleLikeTrack(_)
                    | StreamingAction::BatchFavoriteSelected
                    | StreamingAction::LikeProviderTrack(_)
            );
            let result: Result<String, String> = async {
                match action {
                    StreamingAction::PlayTrack { row,.. } => {
                        if let Some(detail)=detail{
                            runtime.play_provider_collection_row(detail,row,&keys[0],cancel).await
                        }else{
                            runtime.play_search_page_track(page,&keys[0],cancel).await
                        }.map_err(|e|e.to_string())?;
                        // The selected row and transport already show playback, as in StreamingSearch.
                        Ok(String::new())
                    }
                    StreamingAction::EnqueueTrack(_) => {
                        runtime
                            .enqueue_search_track(page, &keys[0], cancel)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("已加入播放队列".into())
                    }
                    StreamingAction::PlayNextTrack(_) => {
                        runtime
                            .play_next_search_track(page, &keys[0], cancel)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("将在下一首播放".into())
                    }
                    StreamingAction::OpenMv(_) => {
                        let _ = runtime
                            .resolve_search_track_mv(page.clone(), &keys[0])
                            .await
                            .map_err(|e| e.to_string())?
                            .ok_or_else(|| "当前曲目暂无可用 MV".to_string())?;
                        runtime
                            .play_search_track(page, &keys[0], cancel)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("正在打开 MV".into())
                    }
                    StreamingAction::LikeProviderTrack(_) => {
                        let n = runtime
                            .like_search_provider_tracks(page, &keys, favorite, cancel)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(if favorite {
                            format!("已在来源喜欢 {n} 首歌曲")
                        } else {
                            format!("已在来源取消喜欢 {n} 首歌曲")
                        })
                    }
                    StreamingAction::AddTracksToPlaylist {
                        playlist_id,
                        new_name,
                        ..
                    } => {
                        let (_, added) = runtime
                            .add_search_tracks_to_playlist(
                                page,
                                &keys,
                                playlist_id,
                                new_name,
                                false,
                                cancel,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(format!("已将 {added} 首歌曲添加到本地歌单"))
                    }
                    StreamingAction::AddTracksToAggregate {
                        aggregate_id,
                        new_name,
                        ..
                    } => {
                        let (_, added) = runtime
                            .add_search_tracks_to_playlist(
                                page,
                                &keys,
                                aggregate_id,
                                new_name,
                                true,
                                cancel,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(format!("已将 {added} 首歌曲添加到歌单"))
                    }
                    StreamingAction::AddTracksToProviderPlaylist { playlist_id, .. } => {
                        let pid_val = serde_json::from_str::<serde_json::Value>(&playlist_id)
                            .unwrap_or_else(|_| serde_json::Value::String(playlist_id));
                        let added = runtime
                            .add_search_tracks_to_provider_playlist(page, &keys, pid_val, cancel)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(format!("已将 {added} 首歌曲添加到在线歌单"))
                    }
                    StreamingAction::DownloadTrackWithQuality { quality, .. } => {
                        let v = page
                            .row(&keys[0])
                            .ok_or("搜索结果已变化，请重新搜索")?;
                        if v.local || v.source == "network" {
                            return Err("本地或网络源曲目无需下载".into());
                        }
                        let q = twilight_core::hub::provider_downloads::ProviderDownloadQuality::parse(&quality)
                            .map_err(|e| e.to_string())?;
                        // Preserve the provider's original fields, but grant its public
                        // artwork at this trusted result boundary before the tag writer sees it.
                        let mut track=v.track.clone();
                        if !track["cover"].as_str().is_some_and(|c|c.starts_with("twilight-media://image/"))
                            && let Some(image)=["coverSource","cover","coverUrl","picUrl"].iter()
                                .filter_map(|k|v.track[*k].as_str()).find_map(|s|runtime.artwork().grant(s)) {
                            track["cover"]=image.into();
                        }
                        runtime
                            .downloads()
                            .create(v.source.clone(), track, q, None)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("已加入下载队列".into())
                    }
                    StreamingAction::ToggleLikeTrack(_)
                    | StreamingAction::BatchFavoriteSelected => {
                        let mut app_tracks = Vec::with_capacity(keys.len());
                        for key in &keys {
                            let track = page.row(key).ok_or("搜索结果已变化，请重新搜索")?;
                            app_tracks.push(track.track.clone());
                        }
                        if !app_tracks.is_empty() {
                            let db = runtime.app().db().clone();
                            let rev = page.library_revision;
                            let stamp = page.version_stamp.clone();
                            tokio::task::spawn_blocking(move || {
                                twilight_core::twilight_db::music_search::set_favorites(
                                    &db,
                                    &app_tracks,
                                    rev,
                                    &stamp,
                                    favorite,
                                    &cancel,
                                )
                            })
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| e.to_string())?;
                        }
                        Ok(if favorite {
                            "已加入应用收藏".into()
                        } else {
                            "已移出应用收藏".into()
                        })
                    }
                    _ => Ok(String::new()),
                }
            }
            .await;
            push_event(
                &events,
                AppEvent::StreamingCommandFinished(request, favorites_changed, result),
            );
        })
        .detach();
    }

    fn open_search_track_local_entity(
        &mut self,
        track_id: &str,
        is_album: bool,
        artist_name: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.search_song_page.as_ref() else {
            return false;
        };
        let Some(v) = page.row(track_id) else {
            return false;
        };
        if !v.local {
            return false;
        }
        let raw_id = v.track["id"].as_str().unwrap_or("");
        let Some(rec) = page.local_records.get(raw_id) else {
            return false;
        };
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        let target_id = if is_album {
            rt.local_album_members(&rec.album_key)
            .ok()
            .and_then(|(_, item)| item.summary["id"].as_str().map(ToOwned::to_owned))
        } else {
            Some(artist_name.trim().to_owned()).filter(|name|!name.is_empty())
        };
        let Some(id) = target_id else {
            return false;
        };
        let kind = if is_album {
            twilight_core::twilight_db::collection_search::Kind::Albums
        } else {
            twilight_core::twilight_db::collection_search::Kind::Artists
        };
        if let Err(error) = self.enter_search_library_detail(LocalDetailTarget { kind, id }, None, true, cx) {
            if let Ok(mut state)=self.shared.lock(){state.streaming.search_status.action_error=Some(error.to_string());}
            cx.notify();
        }
        true
    }

    pub(super) fn open_search_track_info_dialog(&mut self, track_id: &str, cx: &mut Context<Self>) {
        use twilight_pages::dialogs::{TrackTagEditorModel,track_info::TrackInfoDialogModel};
        let catalog_page=self.online_catalog.page.as_ref().filter(|pg|pg.row(track_id).is_some()).cloned();
        let variant=catalog_page.as_ref().or(self.search_song_page.as_ref()).and_then(|page|page.row(track_id));
        let context=variant.and_then(|v|Some((v.source.clone(),v.track["id"].as_str()?.to_owned(),v.local)));
        let version_source_key=variant.and_then(|v|twilight_core::twilight_db::playlist_migration::source_key(&v.track).ok());
        // Never look up an online provider's raw ID in the local track table.
        if context.as_ref().is_none_or(|(_,_,local)|*local) &&
           self.load_track_info_dialog(context.as_ref().map_or(track_id,|(_,id,_)|id.as_str()),0,cx) { return; }

        // Fallback for non-local resolved search tracks (online provider / network sources).
        let catalog_row=catalog_page.as_ref().and_then(|pg|self.runtime.as_ref().and_then(|rt|
            crate::search_page::song_rows(rt,pg,false).ok()?.into_iter().find(|r|r.id==track_id)));
        let search_row = catalog_row.or_else(||self.shared.lock().ok().and_then(|state| {
            state
                .streaming
                .search_tracks
                .iter()
                .find(|t| t.id == track_id)
                .cloned()
        }));
        let Some(row) = search_row else {
            return;
        };
        let source_label = row
            .source_label
            .clone()
            .unwrap_or_else(|| "搜索来源".into());
        let editor = TrackTagEditorModel {
            track_id: row.id.clone(),
            title: row.title.clone(),
            artist: row.artist.clone(),
            album: row.album.clone(),
            album_artist: row.artist.clone(),
            codec_summary: source_label.clone(),
            ..TrackTagEditorModel::default()
        };
        let duration_ms = if row.duration_sec.is_finite() && row.duration_sec > 0.0 {
            (row.duration_sec * 1000.0).round() as u64
        } else {
            0
        };
        let recording=context.as_ref().and_then(|(provider,id,_)|self.runtime.as_ref().map(|rt|twilight_core::recording_editor::RecordingEditor::open(rt.app().db(),provider,id))).unwrap_or_default();
        let info = TrackInfoDialogModel {
            version_source_key,
            recording,
            duration_ms,
            bitrate_kbps: row.bitrate_kbps.unwrap_or(0),
            file_size_bytes: row.file_size_bytes.unwrap_or(0),
            cover_url: row.cover_url.clone(),
            identity_summary: format!("搜索曲目来源：{source_label}"),
            version_count: 1,
            ..TrackInfoDialogModel::default()
        };
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.track_editor = editor;
            dh.model.track_info = info;
            dh.model.active_dialog = Some(DialogKind::TrackInfo);
            cx.notify();
        });
        self.sync_recording_personal(cx);
        self.open_track_metadata(cx);
    }

    pub(super) fn sync_search_downloads(&mut self) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        let tasks = rt
            .downloads()
            .list()
            .into_iter()
            .map(|t| twilight_shell::hub_pages::SearchDownloadTaskSummary {
                id: t.id,
                provider_id: t.provider_id,
                title: t.track.title,
                artist: t.track.artist,
                requested_quality: t.requested_quality.as_str().to_string(),
                actual_quality: t.actual_quality.map(|q| q.as_str().to_string()),
                quality_verified: t.quality_verified,
                status: match t.status {
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Queued => "queued",
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Preparing => "preparing",
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Downloading => "downloading",
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Completed => "completed",
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Failed => "failed",
                    twilight_core::hub::provider_downloads::ProviderDownloadStatus::Cancelled => "cancelled",
                }
                .to_string(),
                progress: t.progress,
                file_size: t.file_size,
                error: t.error,
                warning: t.warning,
                indexed: if t.added_to_library { Some(true) } else { None },
            })
            .collect();
        if let Ok(mut state) = self.shared.lock() {
            state.streaming.search_status.download_tasks = tasks;
        }
    }

    fn handle_search_download_command(
        &mut self,
        action: StreamingAction,
        task_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let tid = task_id.to_string();
        let events = self.event_queue.clone();
        let request = self.search_request;
        gpui_tokio::Tokio::spawn(cx, async move {
            let res: Result<String, String> = async {
                match action {
                    StreamingAction::RetryDownloadTask(_) => {
                        rt.downloads().retry(&tid).await.map_err(|e| e.to_string())?;
                        Ok("已重新加入下载队列".into())
                    }
                    StreamingAction::CancelDownloadTask(_) => {
                        rt.downloads().cancel(&tid).await.map_err(|e| e.to_string())?;
                        Ok("已取消下载".into())
                    }
                    StreamingAction::PlayDownloadedTask(_) => {
                        rt.downloads()
                            .play_downloaded(&tid)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("开始播放本地下载文件".into())
                    }
                    StreamingAction::AddDownloadedToLibrary(_) => {
                        rt.downloads()
                            .add_to_library(&tid)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok("已加入曲库并触发索引".into())
                    }
                    StreamingAction::RevealDownloadedTask(_) => {
                        let path = rt
                            .downloads()
                            .reveal_path(&tid)
                            .map_err(|e| e.to_string())?;
                        #[cfg(target_os = "windows")]
                        {
                            std::process::Command::new("explorer.exe")
                                .arg(format!("/select,{}", path.display()))
                                .spawn()
                                .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                        }
                        #[cfg(target_os = "macos")]
                        {
                            std::process::Command::new("open")
                                .arg("-R")
                                .arg(&path)
                                .spawn()
                                .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                        }
                        #[cfg(all(unix, not(target_os = "macos")))]
                        {
                            let parent = path.parent().unwrap_or(&path);
                            std::process::Command::new("xdg-open")
                                .arg(parent)
                                .spawn()
                                .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                        }
                        Ok("已在文件管理器中定位".into())
                    }
                    _ => Ok(String::new()),
                }
            }
            .await;
            push_event(
                &events,
                AppEvent::StreamingCommandFinished(request, false, res),
            );
        })
        .detach();
    }
}

impl TwilightDesktopApp {
    pub(super) fn handle_streaming_action(&mut self, action: StreamingAction, cx: &mut Context<Self>) {
        if !self.is_tour_mode && let StreamingAction::RequestLogin(id)=&action{self.show_accounts(Some(id.clone()),false,cx);return;}
        if !self.is_tour_mode && self.handle_search_action(&action, cx) {
            return;
        }
        if !self.is_tour_mode {
            match action {
                StreamingAction::SelectTab(tab) => {
                    let target = match tab {
                        StreamingTab::Home => "streaming-home",
                        StreamingTab::Discover => "discover",
                        StreamingTab::Library => "library",
                        StreamingTab::Cloud => "cloud",
                        StreamingTab::Search => "search",
                    };
                    self.navigate_to_page(target, cx);
                }
                StreamingAction::RefreshDaily | StreamingAction::RefreshToplists => {
                    self.discovery_pages.update(cx, |d, cx| d.refresh(cx));
                }
                StreamingAction::StartPersonalFm | StreamingAction::NextPersonalFm => {
                    self.discovery_pages.update(cx, |d, cx| d.start_fm(cx));
                }
                _ => {
                    if let Ok(mut g) = self.shared.lock() {
                        g.streaming.search_status.action_error =
                            Some("此操作请在对应的流媒体专页中执行".into());
                    }
                    cx.notify();
                }
            }
            return;
        }
        if let Ok(mut g) = self.shared.lock() {
            match action {
                StreamingAction::SelectTab(tab) => {
                    g.streaming.active_tab = tab;
                    g.streaming.detail = None;
                }
                StreamingAction::SelectProvider(pid) => g.streaming.active_provider_id = pid,
                StreamingAction::UpdateSearchQuery(q) => g.streaming.search_query = q,
                StreamingAction::SetSearchKind(k) => g.streaming.search_kind = k,
                StreamingAction::RequestLogin(_) => g.active_page_id = "login".into(),
                StreamingAction::CloseDetail => g.streaming.detail = None,
                StreamingAction::SelectDiscoveryCategory(cat) => g.streaming.selected_category = cat,
                StreamingAction::SetDiscoveryOrder(ord) => g.streaming.discovery_order = ord,
                StreamingAction::ToggleDiscoveryHighQuality => {
                    g.streaming.discovery_high_quality = !g.streaming.discovery_high_quality
                }
                StreamingAction::ToggleToplistsExpanded => {
                    g.streaming.toplists_expanded = !g.streaming.toplists_expanded
                }
                _ => {}
            }
        }
    }

    pub(super) fn handle_login_action(&mut self, action: LoginAction, cx: &mut Context<Self>) {
        if !self.is_tour_mode {
            match action {
                LoginAction::ContinueAfterSuccess => self.navigate_to_page("streaming-home", cx),
                _ => self.show_accounts(None, false, cx),
            }
            return;
        }
        if let Ok(mut g) = self.shared.lock() {
            match action {
                LoginAction::SelectProvider(id) => g.login.selected_provider_id = Some(id),
                LoginAction::BackToProviders => g.login.selected_provider_id = None,
                LoginAction::SelectMethod(m) => g.login.active_method = m,
                LoginAction::AcceptDisclaimer => g.login.disclaimer_accepted = true,
                LoginAction::ContinueAfterSuccess => g.active_page_id = "streaming-home".into(),
                _ => {}
            }
        }
    }
}

pub(super) fn render_streaming_view(
    model: &StreamingPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = StreamingPageView::new(
        model.clone(),
        StreamingActions::with_handler(move |a| push_event(&eq, AppEvent::Streaming(a.clone()))),
    );
    if model.active_tab == StreamingTab::Search && model.search_status.native {
        let songs=model.search_status.detail.is_none() && !model.search_query.trim().is_empty() && model.search_kind==twilight_shell::hub_pages::StreamingSearchKind::Songs;
        return div()
            .size_full()
            .when(!songs,|d|d.pb(px(geom.player_bar.bottom_clearance_px.max(96.0))))
            .child(view.available_width(geom.content_rect.width - geom.frame.content_left_padding).search_player_rect(if let Some(grid)=&geom.custom_grid {grid.player_bar}else{(!geom.player_bar.presentation.hidden && geom.player_bar.bounds.height>0.).then_some(geom.player_bar.bounds)}))
            .into_any_element();
    }
    wrap_hub_scrollable(view.into_any_element(), geom)
}

pub(super) fn render_login_view(
    model: &LoginPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = LoginPageView::new(
        model.clone(),
        LoginActions::with_handler(move |a| push_event(&eq, AppEvent::Login(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}
