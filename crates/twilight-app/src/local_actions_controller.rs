use super::*;
#[path="local_actions_controller/library_commands.rs"] mod library_commands;

#[path = "local_actions_controller/analytics.rs"]
mod analytics;
#[path = "local_actions_controller/curation.rs"]
mod curation;
#[path = "local_actions_controller/inbox_files_controller.rs"]
mod inbox_files_controller;
#[path = "local_actions_controller/file_tags_controller.rs"]
mod file_tags_controller;
#[path = "local_actions_controller/maintenance.rs"]
mod maintenance;
#[path = "local_actions_controller/collections.rs"]
mod collections;
#[path = "local_actions_controller/library_refresh.rs"]
mod library_refresh;
pub(super) use library_refresh::install_rows;
#[path = "local_actions_controller/collection_navigation.rs"]
mod collection_navigation;
pub(super) use collection_navigation::Place as CollectionPlace;
#[path = "local_actions_controller/artist_identity_review.rs"]
mod artist_identity_review;

pub(crate) use curation::populate_curation;
pub use curation::{
    PreservedLocalCredit, restore_local_non_primary_credits, snapshot_local_non_primary_credits,
};
pub(crate) use maintenance::populate_maintenance;
#[cfg(feature = "visual-tests")]
pub(super) use maintenance::MaintenanceEvent;

#[derive(Debug, Clone)]
pub enum Event {
    RequestAnalyticsRefresh,
    AnalyticsLoaded {
        generation: u64,
        result: Result<analytics::AnalyticsRefreshPayload, String>,
    },
    AnalyticsClearOpened(
        Result<twilight_pages::dialogs::analytics_clear::AnalyticsClearModel, String>,
    ),
    AnalyticsPlayed(Result<twilight_core::PlaybackCoordinatorState,String>),
    AnalyticsCleared {
        notice: String,
        result: Result<(), String>,
    },
    TrackRated {
        track_id: String,
        result: Result<twilight_core::twilight_db::music_ratings::RatingDetail, String>,
    },
    RequestWatcherTick,
    CollectionArtworkChanged(twilight_core::twilight_db::album_browse::Token),
    WatcherTickFinished {
        library_revision: Option<i64>,
        watcher_changed: bool,
        recent_revision: Option<[i64;2]>,
        error: Option<String>,
    },
    HomeShelvesRead(twilight_pages::local_pages::HomeShelves),
    MetadataSetupSaved(Result<(), String>),
    NcmToplistsLoaded {
        generation: u64,
        cards: Vec<twilight_pages::local_pages::NcmToplistCard>,
    },
    Curation(curation::CurationEvent),
    Maintenance(maintenance::MaintenanceEvent),
}

#[derive(Default)]
pub(crate) struct DomainState {
    collection_load: library_refresh::Latest<Option<collections::Request>>,
    collection_edits: collections::Edits,
    search_refresh: Option<gpui::Task<()>>,
    overview_load: library_refresh::Latest<library_refresh::OverviewRequest>,
    playlist_shelf_generation: u64,
    library_row_load: library_refresh::Latest<library_refresh::Request>,
    library_row_owner: Option<library_refresh::Owner>,
    library_row_target: Option<library_refresh::Owner>,
    nav_places:collection_navigation::Memory,
    pub(crate) analytics_active: bool,
    pub(super) analytics_artist_request: Option<u64>,
    pub(super) analytics_in_flight: bool,
    analytics_refresh_gen: u64,
    last_analytics_refresh: Option<Instant>,
    last_watcher_poll: Option<Instant>,
    watcher_tick_in_flight: bool,
    last_seen_library_revision: Option<i64>,
    last_home_playback_sync: Option<Instant>,
    ncm_toplists_in_flight: bool,
    ncm_toplists_gen: u64,
    ncm_toplists_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    last_ncm_toplists_refresh: Option<Instant>,
    library_commands:library_commands::Commands,
    curation: curation::CurationState,
    maintenance: maintenance::MaintenanceState,
}

#[test]
fn only_unchanged_library_polls_are_quiet() {
    let domain = DomainState {
        last_seen_library_revision: Some(2),
        ..Default::default()
    };
    let quiet = |library_revision, watcher_changed, recent_revision, error| {
        domain.unchanged_poll(&Event::WatcherTickFinished {
            library_revision,
            watcher_changed,
            recent_revision,
            error,
        })
    };
    assert!(quiet(Some(2), false, None, None));
    assert!(!quiet(Some(3), false, None, None));
    assert!(!quiet(Some(2), true, None, None));
    assert!(!quiet(Some(2), false, Some([1, 2]), None));
    assert!(!quiet(Some(2), false, None, Some("read failed".into())));
}

impl DomainState {
    pub(super) fn unchanged_poll(&self, event: &Event) -> bool {
        match event {
            Event::RequestWatcherTick => true,
            Event::WatcherTickFinished {
                library_revision: Some(revision),
                watcher_changed: false,
                recent_revision: None,
                error: None,
            } => self.last_seen_library_revision == Some(*revision),
            _ => false,
        }
    }

    pub(crate) fn reset_curation_modal_guards(&mut self) {
        self.library_commands.draft=None;
        self.curation.reset_modal_guards();
    }

    pub(super) fn begin_ncm_toplists_refresh(
        &mut self,
        force: bool,
        has_cached_cards: bool,
    ) -> Option<(u64, Arc<std::sync::atomic::AtomicBool>)> {
        if self.ncm_toplists_in_flight && !force {
            return None;
        }
        if !force
            && has_cached_cards
            && self
                .last_ncm_toplists_refresh
                .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return None;
        }
        if let Some(prev) = self.ncm_toplists_cancel.take() {
            prev.store(true, std::sync::atomic::Ordering::Release);
        }
        self.ncm_toplists_gen = self.ncm_toplists_gen.saturating_add(1);
        self.ncm_toplists_in_flight = true;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.ncm_toplists_cancel = Some(cancel.clone());
        Some((self.ncm_toplists_gen, cancel))
    }

    pub(super) fn finish_ncm_toplists_refresh(&mut self, generation: u64) -> bool {
        if generation < self.ncm_toplists_gen {
            return false;
        }
        self.ncm_toplists_in_flight = false;
        self.ncm_toplists_cancel = None;
        self.last_ncm_toplists_refresh = Some(Instant::now());
        true
    }

    pub(super) fn begin_analytics_refresh(&mut self) -> u64 {
        self.analytics_refresh_gen = self.analytics_refresh_gen.saturating_add(1);
        self.analytics_in_flight = true;
        self.last_analytics_refresh = Some(Instant::now());
        self.analytics_refresh_gen
    }

    pub(super) fn finish_analytics_refresh(&mut self, generation: u64) -> bool {
        if generation < self.analytics_refresh_gen {
            return false;
        }
        self.analytics_in_flight = false;
        true
    }
}

impl TwilightDesktopApp {
    // An in-page link extends browser history; a sidebar selection starts a new root.
    fn follow_local_page_link(&mut self, id: &str, cx: &mut Context<Self>) {
        let previous = self.current_history_entry(cx);
        let changed = !matches!(&previous, HistoryEntry::Page(page) if page == id);
        self.navigate_to_page(id, cx);
        if self.shell.read(cx).model.active_page_id != id { return; }
        if changed {
            let excess = self.history_back.len().saturating_sub(49);
            self.history_back.drain(..excess);
            self.history_back.push(previous);
        }
        self.history_forward.clear();
        self.sync_shell_chrome(cx);
    }
    pub(super) fn tick_local_domain(&mut self, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            return;
        }
        let active_page = self
            .shared
            .try_lock()
            .ok()
            .map(|s| s.active_page_id.clone());
        let analytics_now = active_page.as_deref() == Some("analytics");
        if analytics_now
            && self.runtime.is_some()
            && !self.local_domain.analytics_in_flight
            && (!self.local_domain.analytics_active
                || self
                    .local_domain
                    .last_analytics_refresh
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(5)))
        {
            self.local_domain.analytics_in_flight = true;
            self.local_domain.last_analytics_refresh = Some(Instant::now());
            push_event(
                &self.event_queue,
                AppEvent::LocalDomainEvent(Event::RequestAnalyticsRefresh),
            );
        }
        self.local_domain.analytics_active = analytics_now;

        if self
            .local_domain
            .last_home_playback_sync
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
        {
            self.local_domain.last_home_playback_sync = Some(Instant::now());
            // This timer runs on the UI thread already. Comparing the projected
            // snapshot here avoids an event-queue wake and a full-window redraw
            // when playback is paused or the home page is not changing.
            self.sync_home_playback(cx);
        }

        if self.runtime.is_some()
            && !self.local_domain.watcher_tick_in_flight
            && self
                .local_domain
                .last_watcher_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.local_domain.last_watcher_poll = Some(Instant::now());
            self.local_domain.watcher_tick_in_flight = true;
            push_event(
                &self.event_queue,
                AppEvent::LocalDomainEvent(Event::RequestWatcherTick),
            );
        }

        self.tick_curation_domain();
        self.tick_maintenance_domain();
    }

    // Track and transport changes arrive immediately; ordinary progress uses the 250 ms tick.
    pub(super) fn sync_home_playback(&self, cx: &mut Context<Self>) {
        let sh = &self.shell.read(cx).model;
        let play_mode = match sh.playback.play_mode {
            PlayModeKind::Sequential => PlaybackOrderMode::Sequential,
            PlayModeKind::ListLoop => PlaybackOrderMode::ListLoop,
            PlayModeKind::RepeatOne => PlaybackOrderMode::Repeat,
            PlayModeKind::Shuffle => PlaybackOrderMode::Shuffle,
            PlayModeKind::Heart => PlaybackOrderMode::Heart,
        };
        let has_active_codec = sh.playback.track_id.is_some()
            && !matches!(sh.hifi.codec.trim(), "" | "—" | "-");
        let next = twilight_pages::local_pages::HomePlaybackSnapshot {
            is_playing: sh.playback.is_playing,
            is_favorite: sh.playback.is_favorite,
            position_sec: sh.playback.position_sec,
            duration_sec: sh.playback.duration_sec,
            volume: f64::from(sh.playback.volume),
            muted: sh.playback.muted,
            play_mode,
            codec: if has_active_codec {
                sh.hifi.codec.trim().to_string()
            } else {
                String::new()
            },
            sample_rate_hz: (sh.playback.track_id.is_some() && sh.hifi.sample_rate_hz > 0)
                .then_some(i64::from(sh.hifi.sample_rate_hz)),
            bit_depth: (sh.playback.track_id.is_some() && sh.hifi.bit_depth > 0)
                .then_some(i64::from(sh.hifi.bit_depth)),
            queue_total: sh.queue.total,
        };
        if self.local_pages.read(cx).model.playback != next {
            self.local_pages.update(cx, |lp, cx| {
                lp.model.playback = next;
                cx.notify();
            });
        }
    }

    pub(super) fn handle_local_domain_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::RequestAnalyticsRefresh => self.refresh_analytics_async(cx),
            Event::AnalyticsLoaded { generation, result } => {
                if !self.local_domain.finish_analytics_refresh(generation) {
                    return;
                }
                match result {
                    Ok(payload) => {
                        self.local_pages.update(cx, |lp, cx| {
                            analytics::apply_analytics_refresh(&mut lp.model, payload);
                            cx.notify();
                        });
                        self.refresh_open_clear_preview(cx);
                    }
                    Err(err) => warn!(%err, "failed to load listening analytics"),
                }
            }
            Event::AnalyticsClearOpened(res) => match res {
                Ok(loaded) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        let ac = &mut dh.model.analytics_clear;
                        ac.today_utc = loaded.today_utc;
                        ac.revision = loaded.revision;
                        ac.daily_totals = loaded.daily_totals;
                        ac.day_track_pairs = loaded.day_track_pairs;
                        ac.total_seconds_all = loaded.total_seconds_all;
                        ac.total_track_count = loaded.total_track_count;
                        ac.has_undated_tracks = loaded.has_undated_tracks;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.analytics_clear.error = format!("加载统计预览失败：{err}");
                        cx.notify();
                    });
                }
            },
            Event::AnalyticsPlayed(result) => match result {
                Ok(state)=>{if let Some(rt)=self.runtime.clone(){self.project_playback(&rt,&state,cx);}}
                Err(err)=>self.report_error(format!("播放失败：{err}"),cx),
            },
            Event::AnalyticsCleared { notice, result } => match result {
                Ok(()) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.analytics_clear.busy = false;
                        dh.model.analytics_clear.error.clear();
                        dh.model.active_dialog = None;
                        cx.notify();
                    });
                    let rt_opt = self.runtime.clone();
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.analytics_v2.clear_notice = Some(notice);
                        if let Some(ref rt) = rt_opt {
                            let _ = crate::library_projection::populate_recent(rt, &mut lp.model);
                        }
                        cx.notify();
                    });
                    self.refresh_analytics_async(cx);
                }
                Err(err) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.analytics_clear.busy = false;
                        dh.model.analytics_clear.error = format!("清除统计失败：{err}");
                        cx.notify();
                    });
                    self.refresh_open_clear_preview(cx);
                }
            },
            Event::TrackRated { track_id, result } => match result {
                Ok(detail) => {
                    let next_steps = detail
                        .value
                        .as_ref()
                        .and_then(|v| v.steps)
                        .map(|s| s.clamp(1, 10) as u8);
                    let next_stars = next_steps.map_or(0, |s| s / 2);
                    self.local_pages.update(cx, |lp, cx| {
                        for list in [
                            &mut lp.model.tracks,
                            &mut lp.model.recent_tracks,
                            &mut lp.model.added_tracks,
                        ] {
                            if let Some(tr) = list.iter_mut().find(|t| t.id == track_id) {
                                tr.rating = next_stars;
                                tr.rating_steps = next_steps;
                            }
                        }
                        lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                        cx.notify();
                    });
                    self.refresh_library_preserving_selection(cx);
                }
                Err(err) => self.report_error(format!("评分失败：{err}"), cx),
            },
            Event::RequestWatcherTick => {
                let Some(runtime) = self.runtime.clone() else {
                    self.local_domain.watcher_tick_in_flight = false;
                    return;
                };
                let recent=self.shell.read(cx).model.active_page_id=="recent";
                let artwork = self.collection_kind(cx).and_then(|kind| {
                    self.local_pages.read(cx).model.collection_grid.as_ref()
                        .filter(|g| !g.loading && g.kind == kind)
                        .and_then(|g| g.artwork_token.clone())
                });
                let home=(self.shell.read(cx).model.active_page_id=="local-home").then(||{let s=&self.local_pages.read(cx).model.home_shelves;(s.library_revision,s.statistics_revision)});
                let updates=self.event_queue.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    if artwork.is_some() && let Err(error) = runtime.sync_album_provider_contexts().await {
                        warn!(%error, "collection provider context refresh failed");
                    }
                    let (library_revision, recent_revision, error) = tokio::task::spawn_blocking(move || {
                        if let Some(token) = artwork
                            && runtime.app().album_browser().observe_display(&token).is_err()
                        {
                            push_event(&updates, AppEvent::LocalDomainEvent(Event::CollectionArtworkChanged(token)));
                        }
                        if let Some(old)=home {
                            if crate::library_projection::home_shelves::stamp(&runtime).ok().is_some_and(|stamp|stamp!=old){
                                let s=crate::library_projection::home_shelves::reported(&runtime);push_event(&updates,AppEvent::LocalDomainEvent(Event::HomeShelvesRead(s)));
                            }
                        }
                        let history=if recent {runtime.recent_history_stamp().map(Some)}else{Ok(None)};
                        match twilight_core::twilight_db::library::get_browse_revision(
                            runtime.app().db(),
                            "library",
                        ) {
                            Ok(rev) => match history {Ok(stamp)=>(Some(rev),stamp,None),Err(e)=>(Some(rev),None,Some(e.to_string()))},
                            Err(err) => (None,None, Some(err.to_string())),
                        }
                    })
                    .await
                    .unwrap_or((None,None, Some("watcher task panicked".to_string())));
                    push_event(
                        &queue,
                        AppEvent::LocalDomainEvent(Event::WatcherTickFinished {
                            library_revision,
                            watcher_changed: false,
                            recent_revision,
                            error,
                        }),
                    );
                })
                .detach();
            }
            Event::CollectionArtworkChanged(token) => {
                if self.collection_kind(cx).is_some() && self.local_pages.read(cx).model.collection_grid.as_ref()
                    .is_some_and(|g| !g.loading && g.artwork_token.as_ref() == Some(&token))
                {
                    self.refresh_collection_grid(cx);
                }
            }
            Event::WatcherTickFinished {
                library_revision,
                watcher_changed,
                recent_revision,
                error,
            } => {
                self.local_domain.watcher_tick_in_flight = false;
                self.refresh_inbox_files_if_changed(cx);
                if let Some(stamp)=recent_revision {self.provider_library.update(cx,|page,cx|page.history_changed(stamp,cx));}
                if let Some(err) = error {
                    warn!(%err, "local watcher tick failed");
                }
                let drifted = match (
                    self.local_domain.last_seen_library_revision,
                    library_revision,
                ) {
                    (None, Some(rev)) => {
                        self.local_domain.last_seen_library_revision = Some(rev);
                        false
                    }
                    (Some(prev), Some(rev)) if rev > prev => {
                        self.local_domain.last_seen_library_revision = Some(rev);
                        true
                    }
                    _ => false,
                };
                if drifted || watcher_changed {
                    self.refresh_library_preserving_selection(cx);
                }
            }
            Event::HomeShelvesRead(s)=>{if self.shell.read(cx).model.active_page_id=="local-home" {self.local_pages.update(cx,|p,cx|{if s.error.is_some() || (s.library_revision>=p.model.home_shelves.library_revision && s.statistics_revision>=p.model.home_shelves.statistics_revision){p.model.home_shelves=s;cx.notify();}});}}
            Event::MetadataSetupSaved(res) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.metadata_consent.saving = false;
                    match res {
                        Ok(()) => {
                            dh.model.metadata_consent = Default::default();
                            dh.model.active_dialog = None;
                        }
                        Err(e) => {
                            dh.model.metadata_consent.error = format!("未能保存，请重试：{e}");
                        }
                    }
                    cx.notify();
                });
                self.refresh_settings_projection();
            }
            Event::NcmToplistsLoaded { generation, cards } => {
                if !self.local_domain.finish_ncm_toplists_refresh(generation) {
                    return;
                }
                let rt_opt = self.runtime.clone();
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.ncm_toplists_loading = false;
                    if !cards.is_empty() || lp.model.ncm_toplists.is_empty() {
                        lp.model.ncm_toplists = cards;
                    }
                    if let Some(ref rt) = rt_opt {
                        crate::library_projection::refresh_ncm_toplist_covers(
                            rt,
                            &mut lp.model.ncm_toplists,
                        );
                    }
                    cx.notify();
                });
            }
            Event::Curation(ev) => self.handle_curation_event(ev, cx),
            Event::Maintenance(ev) => self.handle_maintenance_event(ev, cx),
        }
    }

    pub(super) fn refresh_ncm_toplists_async(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let has_cached = !self.local_pages.read(cx).model.ncm_toplists.is_empty();
        let Some((generation, cancel)) = self
            .local_domain
            .begin_ncm_toplists_refresh(force, has_cached)
        else {
            return;
        };
        if !has_cached {
            self.local_pages.update(cx, |lp, cx| {
                lp.model.ncm_toplists_loading = true;
                cx.notify();
            });
        }
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let cards = match runtime.ncm_toplists(force, cancel).await {
                Ok(raw) => {
                    let covers = CoverResolver::new(&runtime);
                    crate::library_projection::project_ncm_toplists(&raw, Some(&covers))
                }
                Err(err) => {
                    tracing::debug!(%err, "ncm toplists unavailable; keeping graceful empty state");
                    Vec::new()
                }
            };
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::NcmToplistsLoaded { generation, cards }),
            );
        })
        .detach();
    }

    pub(super) fn cancel_saved_playlist(&mut self,cx:&mut Context<Self>){if let Some(f)=self.saved_playlist_cancel.take(){f.store(true,std::sync::atomic::Ordering::Release);self.saved_playlist_epoch=self.saved_playlist_epoch.wrapping_add(1);self.local_pages.update(cx,|p,cx|{p.model.playlist_playback_pending=false;cx.notify()});}}
    pub(super) fn open_saved_playlist(&mut self,playlist_id:String,record:bool,cx:&mut Context<Self>){
                let previous=record.then(||self.current_history_entry(cx));
                self.local_pages.update(cx,|p,_|p.aggregate_error.clear());
                self.cancel_saved_playlist(cx);
                self.search_library_target = None;
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_detail_facts = None);
                let playlist = self
                    .local_pages
                    .read(cx)
                    .model
                    .playlists
                    .iter()
                    .find(|p| p.id == playlist_id)
                    .cloned();
                if let Some(playlist) = playlist {
                    self.close_imported_detail(cx);
                    let imported=!self.is_tour_mode && playlist.external_source_label.is_some();
                    let state=self.runtime.as_ref().and_then(|rt|twilight_core::twilight_db::album_view::AlbumViewState::read_playlist(rt.app().db(),&playlist.title).ok()).unwrap_or_else(twilight_core::twilight_db::album_view::AlbumViewState::playlist_default);
                    if let Some(prev)=previous{self.history_back.push(prev);self.history_forward.clear();}
                    self.local_pages.update(cx, |page, cx| {
                        page.model.route = LocalPageRoute::SongList;
                        page.model.detail_section = LibraryDetailSection::PlaylistDetail;
                        page.model.selected_playlist = Some(playlist);
                        page.model.song_display_mode = SongListDisplayMode::Table;
                        page.model.sort_label = "歌单顺序".into();
                        page.model.manual_view = state;
                        page.model.maintenance.playlist_action_notice=None;
                        page.model.search_query.clear();
                        cx.notify();
                    });
                    if imported{
                        self.playlist_view=None;self.library_view=None;
                        if let Ok(mut g)=self.shared.lock(){g.imported_id=Some(playlist_id.clone())}
                        self.external_detail.update(cx,|v,cx|v.enter(playlist_id,cx));
                    }else{self.refresh_library_view(cx);}
                    self.sync_shell_chrome(cx);
                } else {
                    self.report_error("歌单已被删除，请刷新后重试".into(), cx);
                }
    }

    pub(super) fn refresh_playlist_shelf(&mut self,cx:&mut Context<Self>){
        self.local_domain.playlist_shelf_generation = self.local_domain.playlist_shelf_generation.wrapping_add(1);
        let Some(rt)=self.runtime.as_ref()else{return};
        let result=self.local_pages.update(cx,|p,cx|{
            let result=crate::library_projection::populate_playlists(rt,&mut p.model);cx.notify();result
        });
        if let Err(e)=result{self.report_error(e.to_string(),cx);}
    }

    pub(super) fn load_artist_identities(
        &mut self,
        offset: usize,
        selected: Option<String>,
        candidate_offset: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some(artist) = self.local_pages.read(cx).model.selected_artist.clone() else {
            return;
        };
        let saved_profile=self.artist_profile.read(cx).saved_subject().map(str::to_owned);
        let selected = selected.or_else(|| self.artist_profile.read(cx).current_subject().map(str::to_owned));
        let shared = self.artist_profile.read(cx).shared_profile();
        let model = self.local_pages.update(cx, |page, cx| {
            let model = &mut page.model.artist_identity;
            let request = model.request.wrapping_add(1);
            let previous = if model.artist_id == artist.id {
                model.clone()
            } else {
                Default::default()
            };
            let same_selection = previous.selected == selected;
            *model = twilight_pages::artist_identity::ArtistIdentityModel {
                saved_profile,
                shared,
                request,
                artist_id: artist.id.clone(),
                title: artist.name,
                offset,
                selected,
                candidate_offset,
                pending: true,
                error: String::new(),
                candidates: None,
                detaching: same_selection && previous.detaching,
                history_offset: if same_selection {
                    previous.history_offset
                } else {
                    0
                },
                ..previous
            };
            cx.notify();
            model.clone()
        });
        let queue = self.event_queue.clone();
        let request = model.request;
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                crate::library_projection::artist_identities(&runtime, model)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::ArtistIdentityLoaded {
                    artist_id: artist.id,
                    request,
                    result,
                },
            );
        })
        .detach();
    }

    pub(super) fn detach_artist_identity(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let mut model = self.local_pages.read(cx).model.artist_identity.clone();
        if !model.detaching || model.pending {
            return;
        }
        let Some(link) = model
            .entries
            .iter()
            .find(|entry| Some(&entry.id) == model.selected.as_ref())
            .and_then(|e| e.identity.link.clone())
        else {
            return;
        };
        let request = model.request.wrapping_add(1);
        model.request = request;
        model.pending = true;
        model.error.clear();
        self.local_pages.update(cx, |page, cx| {
            page.model.artist_identity = model.clone();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        let artist_id = model.artist_id.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                twilight_core::twilight_db::music_identity::detach(
                    runtime.app().db(),
                    &link.id,
                    link.revision,
                    now_epoch_ms(),
                )?;
                model.detaching = false;
                model.history_offset = 0;
                crate::library_projection::artist_identities(&runtime, model)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::ArtistIdentityLoaded {
                    artist_id,
                    request,
                    result,
                },
            );
        })
        .detach();
    }

    pub(super) fn refresh_library(&mut self, cx: &mut Context<Self>) {
        self.request_library_overview(false, None, cx);
    }

    pub(super) fn refresh_library_view(&mut self, cx: &mut Context<Self>) {
        self.local_domain.search_refresh.take();
        self.refresh_library_view_impl(false, cx);
    }

    fn refresh_library_view_impl(&mut self, preserve_selection: bool, cx: &mut Context<Self>) {
        self.local_domain.library_row_load.replace(None);
        self.local_domain.library_row_target = None;
        if self.shared.lock().is_ok_and(|s|s.imported_id.is_some()){return}
        self.sync_artist_profile(cx);
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if self.refresh_collection_grid(cx) { return; }
        self.local_pages.update(cx,|lp,cx|{
            let q=lp.model.search_query.trim().to_owned();
            let show=lp.model.route==LocalPageRoute::SongList && lp.model.detail_section!=LibraryDetailSection::ArtistDetail && !q.is_empty();
            if !show{lp.people_search=None;return}
            if let Some(p)=&lp.people_search {p.update(cx,|p,cx|p.set_query(q,cx));}
            else { let panel=cx.new(|cx|twilight_pages::local_pages::people_search::Panel::new(runtime.clone(),q,cx));
                cx.subscribe(&panel,|_,_,_:&twilight_pages::local_pages::people_search::ExpansionChanged,cx|cx.notify()).detach();
                lp.people_search=Some(panel); }
        });
        if self.update_online_catalog(cx){return}
        if self.refresh_search_library_detail_preserving(preserve_selection, cx) {
            return;
        }
        let (route, detail_section) = {
            let model = &self.local_pages.read(cx).model;
            (model.route, model.detail_section)
        };
        if route == LocalPageRoute::RecentPlayback {
            self.provider_library.update(cx,|page,cx|page.refresh_recent(cx));
            return;
        }
        if route == LocalPageRoute::ListeningAnalytics {
            self.refresh_analytics_async(cx);
            return;
        }
        if route == LocalPageRoute::SongList
            && detail_section == LibraryDetailSection::LibraryMaintenance
        {
            self.on_maintenance_library_refreshed(cx);
            return;
        }
        if route == LocalPageRoute::SongList && self.local_pages.read(cx).model.song_display_mode == SongListDisplayMode::FolderGrid {
            let search = self.local_pages.read(cx).model.search_query.clone();
            self.request_library_rows(library_refresh::Query::Folders(search), preserve_selection, cx);
            return;
        }
        if self.try_refresh_curation_view(cx) {
            return;
        }
        let model = &self.local_pages.read(cx).model;
        if model.route == LocalPageRoute::SongList
            && model.detail_section == LibraryDetailSection::PlaylistDetail
        {
            let Some(playlist) = model.selected_playlist.as_ref() else {
                return;
            };
            let (sort, direction) = match model.sort_label.as_str() {
                "名称 A-Z" => (Some(LibrarySort::Title), SortDirection::Asc),
                "名称 Z-A" => (Some(LibrarySort::Title), SortDirection::Desc),
                "艺术家" => (Some(LibrarySort::Artist), SortDirection::Asc),
                "时长" => (Some(LibrarySort::Duration), SortDirection::Desc),
                _ => (None, SortDirection::Asc),
            };
            let request = library_refresh::Query::Playlist {
                id: playlist.id.clone(),
                query: twilight_core::twilight_db::playlist_view::PlaylistQuery {
                    search: model.search_query.clone(),
                    sort,
                    direction,
                },
                state: model.manual_view.clone(),
            };
            self.request_library_rows(request, preserve_selection, cx);
            return;
        }
        let home = model.route == LocalPageRoute::Home;
        let (sort, direction) = match model.sort_label.as_str() {
            _ if home => (LibrarySort::RowOrder, SortDirection::Asc),
            "名称 Z-A" => (LibrarySort::Title, SortDirection::Desc),
            "艺术家" => (LibrarySort::Artist, SortDirection::Asc),
            "时长" => (LibrarySort::Duration, SortDirection::Desc),
            _ => (LibrarySort::Title, SortDirection::Asc),
        };
        let mut query = LibraryQuery {
            search: (!home && !model.search_query.trim().is_empty()).then(|| model.search_query.clone()),
            album_key: (model.detail_section == LibraryDetailSection::AlbumDetail)
                .then(|| model.selected_album.as_ref().map(|a| a.id.clone()))
                .flatten(),
            artist_key: (model.detail_section == LibraryDetailSection::ArtistDetail)
                .then(|| model.selected_artist.as_ref().map(|a| a.id.clone()))
                .flatten(),
            genre: matches!(
                model.detail_section,
                LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
            )
            .then(|| model.active_genre.clone())
            .flatten(),
            genre_separators: Some(runtime.app().settings().snapshot().genre_separators),
            sort,
            direction,
            ..Default::default()
        };
        self.apply_curation_library_filter(&mut query, cx);
        let model = &self.local_pages.read(cx).model;
        let catalog = !home && model.route==LocalPageRoute::SongList
            && model.song_display_mode==SongListDisplayMode::Table
            && model.detail_section==LibraryDetailSection::Tracks && model.curation.active_folder.is_none();
        let table = if query.dir_path.is_some() && query.folder_roots.is_some() {
            Some((model.search_query.clone(), model.curation.folder_view.clone()))
        } else if catalog && (model.catalog_view != twilight_core::twilight_db::album_view::AlbumViewState::catalog_default() || !model.search_query.trim().is_empty()) {
            Some((model.search_query.clone(), model.catalog_view.clone()))
        } else {
            None
        };
        let anchor = model.active_track_id.clone();
        self.request_library_rows(library_refresh::Query::Library { query, table, anchor }, preserve_selection, cx);
    }

    pub(super) fn request_library_detail_rows(
        &mut self,
        request: super::search_local_detail::DetailRefresh,
        preserve_selection: bool,
        cx: &mut Context<Self>,
    ) {
        self.request_library_rows(library_refresh::Query::Detail(request), preserve_selection, cx);
    }

    pub(super) fn refresh_library_preserving_selection(&mut self, cx: &mut Context<Self>) {
        self.request_library_overview(true, None, cx);
    }

    fn debounce_library_search(&mut self, cx: &mut Context<Self>) {
        self.local_domain.library_row_load.replace(None);
        let owner = library_refresh::Owner::current(self, cx);
        self.local_domain.library_row_target = Some(owner.clone());
        self.local_domain.search_refresh = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = weak.update(cx, |app, cx| {
                if library_refresh::Owner::current(app, cx) == owner {
                    app.refresh_library_view_impl(false, cx);
                }
            });
        }));
    }

    pub(super) fn play_library_index(
        &mut self,
        index: usize,
        mode: PlaybackOrderMode,
        cx: &mut Context<Self>,
    ) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if runtime.app().playback().native().is_none() {
            self.report_error("音频引擎不可用，无法开始播放".into(), cx);
            return;
        }
        if let Some(view) = self.playlist_view.clone().filter(|_| {
            self.local_pages.read(cx).model.detail_section == LibraryDetailSection::PlaylistDetail
        }) {
            if self.local_pages.read(cx).model.playlist_playback_pending {
                return;
            }
            self.local_pages.update(cx, |page, cx| {
                page.model.playlist_playback_pending = true;
                cx.notify();
            });
            self.saved_playlist_epoch=self.saved_playlist_epoch.wrapping_add(1);let epoch=self.saved_playlist_epoch;
            let cancel=Arc::new(std::sync::atomic::AtomicBool::new(false));self.saved_playlist_cancel=Some(cancel.clone());
            let queue = self.event_queue.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                let result=runtime.play_saved_playlist(view,index,mode,cancel).await.map(|_|()).map_err(|e|e.to_string());
                push_event(&queue, AppEvent::SavedPlaylistPlaybackFinished(epoch,result));
            })
            .detach();
            return;
        }
        let Some(view) = self.library_view.clone() else {
            return;
        };
        self.play_displayed_library_row(runtime,view,Some(index),mode,cx);
    }

    fn play_library_all(&mut self, mode: PlaybackOrderMode, cx: &mut Context<Self>) {
        let start = if mode == PlaybackOrderMode::Shuffle {
            if let Some(view) = &self.playlist_view {
                let eligible = (0..view.entry_ids.len()).filter(|&i| {
                    view.aggregate.as_ref().is_none_or(|a| !a.rows[i].preference_unavailable)
                }).collect::<Vec<_>>();
                if eligible.is_empty() { return; }
                eligible[uuid::Uuid::new_v4().as_u128() as usize % eligible.len()]
            } else if let (Some(view), Some(rt)) = (self.library_view.clone(), self.runtime.clone()) {
                self.play_displayed_library_row(rt, view, None, mode, cx);
                return;
            } else { 0 }
        } else { 0 };
        self.play_library_index(start, mode, cx);
    }

    pub(super) fn current_library_mode(&self)->PlaybackOrderMode {
        match self.runtime.as_ref().map(|r|r.app().playback().play_mode()) {
            Some(mode) if mode!=PlaybackOrderMode::Heart=>mode,
            _=>PlaybackOrderMode::Sequential,
        }
    }

    pub(super) fn dismiss_track_context(&mut self, cx: &mut Context<Self>) {
        self.track_context_request += 1;
        self.track_context = None;
        self.local_pages.update(cx, |view, cx| {
            if view.context_menu.take().is_some() {
                cx.notify();
            }
        });
    }

    fn reveal_local_file(&mut self, path: String, cx: &mut Context<Self>) {
        use twilight_ui::overlays::{GlobalNoticeRequest, ToastKind};
        use twilight_win32::error::Win32Error;

        let en = twilight_ui::ActiveLocaleState::current(cx).is_en();
        let work = cx.background_executor().spawn(async move {
            twilight_win32::window_ops::reveal_file_in_explorer(std::path::Path::new(&path))
        });
        cx.spawn(async move |weak, cx| {
            let Err(error) = work.await else { return };
            let message = match error {
                Win32Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if en { "The audio file was moved or deleted." } else { "找不到音频文件，可能已被移动或删除。" }.to_owned()
                }
                e if en => format!("Could not show the file in Explorer: {e}"),
                e => format!("无法打开文件所在位置：{e}"),
            };
            let _ = weak.update(cx, |app, cx| {
                app.push_global_notice(GlobalNoticeRequest::new(ToastKind::Warning, message), cx);
            });
        }).detach();
    }

    pub(super) fn open_playlist_picker(&mut self,input:crate::playlist_picker::Input,cx:&mut Context<Self>){
        let Some(rt)=self.runtime.clone() else{return};
        let imported=match &input {
            crate::playlist_picker::Input::Imported(m, ..)=>Some(m.playlist_id.clone()),
            _=>None,
        };
        let picker=crate::playlist_picker::Picker::open(rt,input,cx);
        let lease=self.local_pages.read(cx).selection.lease_id;
        cx.subscribe(&picker,move|s,_,event:&crate::playlist_picker::Closed,cx|{
            s.playlist_picker=None;
            if event.complete {
                if let Some(id)=&imported {
                    s.external_detail.update(cx,|detail,cx|detail.batch_finished(id,cx));
                } else {
                    s.local_pages.update(cx,|p,cx|{p.selection.clear_if_lease(lease);cx.notify()});
                }
            }
            if event.changed {
                s.refresh_playlist_shelf(cx);
                if s.playlist_view.is_some(){s.refresh_library_view(cx)}
            }
            cx.notify()
        }).detach();
        self.playlist_picker=Some(picker);
        cx.notify()
    }
    fn pick_library_tracks(&mut self, tracks:&[twilight_core::twilight_db::library::TrackRecord],cx:&mut Context<Self>){
        let Some(rt)=self.runtime.as_ref() else{return};
        let result=rt.app().db().read(|conn|tracks.iter().map(|t|twilight_core::twilight_db::music_search::track_data(conn,t)).collect::<twilight_core::twilight_db::DbResult<Vec<_>>>());
        match result {
            Ok(items)=>self.open_playlist_picker(crate::playlist_picker::Input::Tracks(items),cx),
            Err(e)=>self.report_error(e.to_string(),cx),
        }
    }
    pub(super) fn handle_local_action(&mut self, action: LocalPagesAction, cx: &mut Context<Self>) {
        if let LocalPagesAction::ContextCommand(k)=&action
            && matches!(k.as_str(),"playlist:history"|"playlist:edit")
            && let Some(rt)=self.runtime.clone() {
            let view=if k=="playlist:edit" {self.playlist_view.clone()}else{None};
            let tools=crate::playlist_tools::Panel::open(rt,view,cx);
            cx.subscribe(&tools,move|s,_,event:&crate::playlist_tools::Done,cx|{
                s.playlist_tools=None;
                if event.changed {
                    s.refresh_playlist_shelf(cx);
                    if s.playlist_view.is_some(){s.refresh_library_view(cx)}
                }
                if let Some(id)=&event.cover {
                    s.handle_local_action(LocalPagesAction::Maintenance(twilight_pages::local_pages::MaintenanceAction::PickPlaylistCover{playlist_id:id.clone()}),cx)
                }
                cx.notify();
            }).detach();
            self.playlist_tools=Some(tools);
            cx.notify();
            return
        }
        if let LocalPagesAction::ContextCommand(k)=&action
            && let Some(view)=self.playlist_view.clone() {
            if matches!(k.as_str(),"playlist:manage"|"playlist:invert"){
                self.local_pages.update(cx,|p,cx|{
                    if k=="playlist:invert" {p.selection.managing=true;p.selection.invert();}
                    else if p.selection.managing {p.selection.clear()}
                    else {p.selection.managing=true}
                    cx.notify()
                });
                return;
            }
            if k=="playlist:group" {
                if let Some(rt)=&self.runtime{
                    match twilight_core::twilight_db::playlist_batch::set_grouped(rt.app().db(),&view,view.aggregate.is_none()){
                        Ok(())=>{self.local_pages.update(cx,|p,cx|{p.selection.clear();cx.notify()});self.refresh_library_view(cx);}
                        Err(e)=>self.report_error(e.to_string(),cx),
                    }
                }
                return;
            }
            if k=="playlist:clean" {
                self.open_playlist_picker(crate::playlist_picker::Input::Clean(view),cx);
                return;
            }
        }
        if !self.is_tour_mode && self.handle_manual_member_action(&action,cx){return;}
        if !matches!(action, LocalPagesAction::ContextCommand(_)) {
            self.dismiss_track_context(cx);
        }
        match action {
            LocalPagesAction::AlbumRating(action) => self.handle_album_rating(action, cx),
            LocalPagesAction::FavoriteAlbumTracks => self.toggle_album_favorites(cx),
            LocalPagesAction::OpenAlbumVersions => self.open_album_versions(cx),
            LocalPagesAction::CreateAlbumPlaylist => self.open_album_playlist(cx),
            LocalPagesAction::OpenTrackContext {
                track_id,
                row_index,
                x,
                y,
            } => {
                let Some(runtime) = self.runtime.clone() else {
                    return;
                };
                let request = self.track_context_request;
                let local = self.local_pages.read(cx);
                let ranges = local.selection.selected_ranges.clone();
                let view = (local.model.route == LocalPageRoute::SongList)
                    .then(|| self.library_view.clone())
                    .flatten();
                let playlist = (local.model.route == LocalPageRoute::SongList
                    && local.model.detail_section == LibraryDetailSection::PlaylistDetail)
                    .then(|| self.playlist_view.clone())
                    .flatten();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = tokio::task::spawn_blocking(move || {
                        if let Some(playlist) = playlist {
                            let index =
                                row_index.ok_or_else(|| anyhow::anyhow!("缺少歌单条目位置"))?;
                            return crate::library_context::TrackContext::capture_playlist(
                                runtime.app(),
                                &playlist,
                                index,
                                &track_id,
                                &ranges,
                            )
                            .map(Arc::new);
                        }
                        let view = view
                            .as_ref()
                            .map(|view| view.lock().map_err(|_| anyhow::anyhow!("曲库视图不可用")))
                            .transpose()?;
                        crate::library_context::TrackContext::capture_at(
                            runtime.app(),
                            view.as_deref(), row_index,
                            &track_id,
                            &ranges,
                        )
                        .map(Arc::new)
                    })
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| error.to_string()));
                    push_event(&queue, AppEvent::TrackContextReady(request, x, y, result));
                })
                .detach();
            }
            LocalPagesAction::DismissContext => {}
            LocalPagesAction::ContextCommand(command) => {
                let Some(context) = self.track_context.clone() else {
                    return;
                };
                let Some(runtime) = self.runtime.clone() else {
                    return;
                };
                if self.try_library_command(&command,context.clone(),cx){return;}
                if self.try_handle_curation_context_command(&command, &context, cx)
                    || self.try_handle_maintenance_context_command(&command, &context, cx)
                {
                    return;
                }
                match command.as_str() {
                    "play-movie" if context.tracks.len()==1 && !matches!(context.clicked.source.as_str(),"radio"|"podcast") => {
                        let id=context.clicked.id.clone();self.movie.request_cinema(&id);
                        let playback=&self.shell.read(cx).model.playback;
                        if playback.track_id.as_deref()==Some(&id){if !playback.is_playing{self.toggle_play_pause(cx);}}
                        else if let Some((snapshot,index))=&context.playlist_play_row {
                            let (view,index)=(snapshot.clone(),*index);let rt=runtime.clone();let q=self.event_queue.clone();
                            let mode = self.current_library_mode();
                            cx.background_executor().spawn(async move{
                                let result=rt.app().playback().load_playlist(&view,index,mode).map(|_|()).map_err(|e|e.to_string());
                                push_event(&q,AppEvent::PlaylistPlaybackFinished(result));
                            }).detach();
                        }else if self.library_view.is_some(){self.handle_local_action(LocalPagesAction::PlayTrack(id),cx);}
                        else{
                            let items=self.local_pages.read(cx).model.tracks.iter().map(|t|QueueInsertItem{track_id:t.id.clone(),snapshot_json:None}).collect::<Vec<_>>();
                            let Some(i)=items.iter().position(|t|t.track_id==id)else{self.movie.close();self.report_error("歌曲已不在当前列表，请重新选择".into(),cx);return;};
                            match runtime.app().playback().load_tracks(&items,i,self.current_library_mode(),"library",true){Ok(st)=>self.project_playback(&runtime,&st,cx),Err(e)=>{self.movie.close();self.report_error(e.to_string(),cx);return;}}
                        }
                        self.set_playing_page_open(true,cx);
                    }
                    "playlist-pick" => self.pick_library_tracks(&context.tracks,cx),
                    "playlist-create" => {
                        self.playlist_edit_target = None;
                        self.playlist_create_tracks = context.tracks.clone();
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.playlist_dialog_mode = PlaylistDialogMode::Create;
                            host.model.playlist_dialog_error.clear();
                            host.model.playlist_name_input.clear();
                            host.model.active_dialog = Some(DialogKind::PlaylistAction);
                            cx.notify();
                        });
                    }
                    "copy" => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(context.copy_text()))
                    }
                    "reveal" => {
                        self.reveal_local_file(context.clicked.portable_path.clone(), cx);
                    }
                    "album" => self.handle_local_action(
                        LocalPagesAction::OpenAlbum(context.clicked.album_key.clone()),
                        cx,
                    ),
                    _ => {
                        if let Some(artist) = command.strip_prefix("artist:") {
                            self.handle_local_action(
                                LocalPagesAction::OpenArtist(artist.into()),
                                cx,
                            );
                            return;
                        }
                        let queue = self.event_queue.clone();
                        let selection_lease = self.local_pages.read(cx).selection.lease_id;
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let action = command.clone();
                            let result = tokio::task::spawn_blocking(move || {
                                context.run(runtime.app(), &action)
                            })
                            .await
                            .map_err(|error| error.to_string())
                            .and_then(|result| result.map_err(|error| error.to_string()));
                            push_event(
                                &queue,
                                AppEvent::TrackContextFinished {
                                    command,
                                    selection_lease,
                                    result,
                                },
                            );
                        })
                        .detach();
                    }
                }
            }
            LocalPagesAction::ReportError(error) => self.report_error(error, cx),
            LocalPagesAction::RefreshStaleRows => self.refresh_library_preserving_selection(cx),
            LocalPagesAction::NavigateRoute(route) => {
                self.search_library_target = None;
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_detail_facts = None);
                self.local_pages.update(cx, |lp, _| lp.model.route = route);
                if route != LocalPageRoute::SongList {
                    self.playlist_view = None;
                }
            }
            LocalPagesAction::SetCatalogView(change) => {
                self.cancel_library_command();
                let Some(rt)=self.runtime.clone() else {return};
                let m=&self.local_pages.read(cx).model;
                if m.route!=LocalPageRoute::SongList || m.detail_section!=LibraryDetailSection::Tracks {return}
                let owner=m.curation.active_folder.clone();
                let current=if owner.is_some(){&m.curation.folder_view}else{&m.catalog_view};
                let mut next=current.clone();
                if change==twilight_pages::local_pages::AlbumViewChange::Reset {next=twilight_core::twilight_db::album_view::AlbumViewState::catalog_default();}
                else if let Err(e)=change.apply(&mut next){self.report_error(e,cx);return;}
                if &next==current{return}
                let saved=match &owner {Some(path)=>next.save_folder(rt.app().db(),path),None=>next.save_catalog(rt.app().db())};
                if let Err(e)=saved{self.report_error(e.to_string(),cx);return;}
                self.local_pages.update(cx,|p,_|if owner.is_some(){p.model.curation.folder_view=next}else{p.model.catalog_view=next});
                self.refresh_library_view(cx);
            }
            LocalPagesAction::SetAlbumView(owner, change) => {
                self.cancel_library_command();
                if self
                    .search_library_target
                    .as_ref()
                    .is_none_or(|t| t.id != owner)
                {
                    return;
                }
                let mut next = self.local_pages.read(cx).model.album_view.clone();
                if let Err(message) = change.apply(&mut next) {
                    self.report_error(message, cx);
                    return;
                }
                let Some(target) = self.search_library_target.as_ref().filter(|t| {
                    t.kind == twilight_core::twilight_db::collection_search::Kind::Albums
                }) else {
                    return;
                };
                let Some(rt) = self.runtime.as_ref() else {
                    return;
                };
                if next == self.local_pages.read(cx).model.album_view {
                    return;
                }
                if let Err(error) = next.save(rt.app().db(), &target.id) {
                    self.report_error(format!("保存专辑视图失败：{error}"), cx);
                    return;
                }
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_view = next);
                self.refresh_library_view(cx);
            }
            LocalPagesAction::SetSearchQuery(q) => {
                self.cancel_library_command();
                let changed = self.local_pages.update(cx, |page, cx| {
                    if page.model.search_query == q { return false; }
                    if page.model.detail_section == LibraryDetailSection::AlbumDetail {
                        let mut scroll = page.table_scroll.0.borrow_mut();
                        scroll.deferred_scroll_to_item = None;
                        scroll.base_handle.set_offset(gpui::point(px(0.), px(0.)));
                    }
                    page.model.search_query = q;
                    cx.notify();
                    true
                });
                if changed { self.debounce_library_search(cx); }
            }
            LocalPagesAction::ToggleOnlineSearch => {
                self.local_pages.update(cx, |lp, _| {
                    lp.model.online_search_enabled = !lp.model.online_search_enabled;
                });
                self.refresh_library_view(cx);
            }
            LocalPagesAction::SetCollectionSort(sort) => self.change_collection_view(Some(sort), None, cx),
            LocalPagesAction::SetCollectionGenre(genre) => self.change_collection_view(None, Some(genre), cx),
            LocalPagesAction::CycleSortOrder => {
                self.cancel_library_command();
                self.local_pages.update(cx, |lp, _| {
                    let next = match lp.model.sort_label.as_str() {
                        "歌单顺序" => "名称 A-Z",
                        "名称 A-Z" => "名称 Z-A",
                        "名称 Z-A" => "艺术家",
                        "艺术家" => "时长",
                        "时长"
                            if lp.model.detail_section == LibraryDetailSection::PlaylistDetail =>
                        {
                            "歌单顺序"
                        }
                        _ => "名称 A-Z",
                    };
                    lp.model.sort_label = next.into();
                    match next {
                        "名称 Z-A" => {
                            lp.model.tracks.sort_by(|a, b| b.title.cmp(&a.title));
                            lp.model.albums.sort_by(|a, b| b.title.cmp(&a.title));
                            lp.model.artists.sort_by(|a, b| b.name.cmp(&a.name));
                        }
                        "艺术家" => {
                            lp.model.tracks.sort_by(|a, b| a.artist.cmp(&b.artist));
                            lp.model.albums.sort_by(|a, b| a.artist.cmp(&b.artist));
                            lp.model.artists.sort_by(|a, b| a.name.cmp(&b.name));
                        }
                        "时长" => {
                            lp.model.tracks.sort_by(|a, b| {
                                b.duration_sec
                                    .partial_cmp(&a.duration_sec)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                        }
                        _ => {
                            lp.model.tracks.sort_by(|a, b| a.title.cmp(&b.title));
                            lp.model.albums.sort_by(|a, b| a.title.cmp(&b.title));
                            lp.model.artists.sort_by(|a, b| a.name.cmp(&b.name));
                        }
                    }
                    lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                });
                self.refresh_library_view(cx);
            }
            LocalPagesAction::RefreshLibrary => {self.clear_online_catalog(cx);self.refresh_library(cx)},
            LocalPagesAction::SetDisplayMode(mode) => {
                self.local_pages
                    .update(cx, |lp, _| lp.model.song_display_mode = mode);
            }
            LocalPagesAction::SetDetailSection(sec) => {
                self.local_pages.update(cx, |lp, _| {
                    lp.model.detail_section = sec;
                    if matches!(
                        sec,
                        LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
                    ) {
                        lp.model.active_genre = None;
                        lp.model.search_query.clear();
                    }
                });
                if sec == LibraryDetailSection::ArtistIdentity {
                    self.load_artist_identities(0, None, 0, cx);
                }
                self.refresh_curation_section_data(cx);
                self.refresh_library_view(cx);
                self.sync_shell_chrome(cx);
            }
            LocalPagesAction::UseArtistProfile{id,target,reset}=>{
                self.artist_profile.update(cx,|s,cx|s.choose_receipt((!reset).then_some(twilight_core::hub::artist_profile::ArtistProfileReceipt{entity_id:id,target_id:target,revision:0}),cx));}
            LocalPagesAction::ArtistIdentityPage(offset) => {
                self.load_artist_identities(offset, None, 0, cx)
            }
            LocalPagesAction::SelectArtistIdentity(id) => {
                let model = &self.local_pages.read(cx).model.artist_identity;
                if model.entries.iter().any(|e| e.id == id) {
                    let offset = model.offset;
                    self.artist_profile.update(cx, |p, cx| p.select_subject(id.clone(), cx));
                    self.load_artist_identities(offset, Some(id), 0, cx);
                }
            }
            LocalPagesAction::ArtistIdentityReview(generation, intent) => self.artist_identity_intent(generation, intent, cx),
            LocalPagesAction::ArtistIdentityCandidates(offset) => {
                let model = &self.local_pages.read(cx).model.artist_identity;
                self.load_artist_identities(model.offset, model.selected.clone(), offset, cx);
            }
            LocalPagesAction::ArtistIdentityHistory(offset) => {
                self.local_pages.update(cx, |page, _| {
                    page.model.artist_identity.history_offset = offset
                });
                let model = &self.local_pages.read(cx).model.artist_identity;
                self.load_artist_identities(
                    model.offset,
                    model.selected.clone(),
                    model.candidate_offset,
                    cx,
                );
            }
            LocalPagesAction::ArtistIdentityDetach(detaching) => {
                self.local_pages.update(cx, |page, cx| {
                    if !page.model.artist_identity.pending {
                        page.model.artist_identity.detaching = detaching;
                        cx.notify();
                    }
                })
            }
            LocalPagesAction::ConfirmArtistIdentityDetach => self.detach_artist_identity(cx),
            LocalPagesAction::SetGenreSort(sort) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.genre_sort = sort;
                    lp.genre_scroll.set_offset(gpui::Point::default());
                    cx.notify();
                });
            }
            LocalPagesAction::SetRecentScope(scope) => {
                let rt_opt = self.runtime.clone();
                let res = self.local_pages.update(cx, |lp, cx| {
                    lp.model.recent_scope = scope;
                    let r = if let Some(ref rt) = rt_opt {
                        crate::library_projection::populate_recent(rt, &mut lp.model)
                    } else {
                        Ok(())
                    };
                    cx.notify();
                    r
                });
                if let Err(err) = res {
                    self.report_error(format!("切换最近播放范围失败：{err}"), cx);
                }
            }
            LocalPagesAction::PlayAllTracks => {
                if self.online_play(None,false,cx){return;}
                if self.library_view.is_some() || self.playlist_view.is_some() {
                    self.play_library_all(self.current_library_mode(), cx);
                    return;
                }
                self.activate_track_index(0, cx);
            }
            LocalPagesAction::ShuffleAllTracks => {
                if self.online_play(None,true,cx){return;}
                if self.playlist_view.is_none() && let (Some(view),Some(rt))=(self.library_view.clone(),self.runtime.clone()) {
                    self.play_displayed_library_row(rt,view,None,PlaybackOrderMode::Shuffle,cx);return;
                }
                if self.playlist_view.is_some() {
                    self.play_library_all(PlaybackOrderMode::Shuffle, cx);
                    return;
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.play_mode = PlayModeKind::Shuffle;
                });
                if let Some(rt) = &self.runtime {
                    let _ = rt
                        .app()
                        .playback()
                        .set_play_mode(PlaybackOrderMode::Shuffle);
                }
                let len = self.shell.read(cx).model.queue.rows.len();
                if len > 0 {
                    let pick = (now_epoch_ms().unsigned_abs() as usize) % len;
                    self.activate_track_index(pick, cx);
                }
            }
            LocalPagesAction::SelectWholeCatalog => {
                self.local_pages.update(cx,|page,cx|{page.selection.select_all();cx.notify();});
            }
            LocalPagesAction::CatalogRow { id, index, gesture } => {
                use twilight_pages::local_pages::catalog_table::Gesture;
                let page = self.local_pages.read(cx);
                let accepts_rows=matches!(page.model.detail_section,LibraryDetailSection::Tracks|LibraryDetailSection::PlaylistDetail|LibraryDetailSection::AlbumDetail)
                    || (page.model.detail_section==LibraryDetailSection::ArtistDetail && page.artist_track_section);
                if page.model.route!=LocalPageRoute::SongList || !accepts_rows {return;}
                let in_playlist = page.model.detail_section == LibraryDetailSection::PlaylistDetail;
                // A queued input can run after a search/sort has replaced its rows.
                let current = match page.library_rows.as_ref() {
                    Some(source) => (source.read)(index..index+1).ok().and_then(|rows| rows.into_iter().next().map(|(_,t)|t.id)),
                    None => page.model.tracks.get(index).map(|t| t.id.clone()),
                };
                if current.as_deref()!=Some(&id) { return; }
                match gesture {
                    Gesture::Info => { if self.online_catalog.page.is_some(){self.open_search_track_info_dialog(&id,cx);}else{self.load_track_info_dialog(&id, 0, cx);} }
                    Gesture::Album | Gesture::Artist => {
                        let id=if let Some(v)=self.online_catalog.page.as_ref().and_then(|p|p.row(&id)) {
                            if !v.local {
                                let mut track = v.track.clone();
                                track["source"] = v.source.clone().into();
                                self.open_table_attribute(track, gesture==Gesture::Album, cx);
                                return;
                            }
                            v.track["id"].as_str().unwrap_or("").to_owned()
                        }else{id};
                        let Some(rt) = &self.runtime else { return; };
                        let db=rt.app().db();
                        if in_playlist && let Some(view) = self.playlist_view.as_ref().filter(|v|v.has_provider_rows || v.aggregate.is_some()) {
                            use twilight_core::twilight_db::playlist_view::{read_playlist_rows,snapshot_metadata};
                            match read_playlist_rows(db,view,index..index+1) {
                                Ok(rows) => if let Some((_,row)) = rows.first()
                                    && row.track.is_none() && row.item.track_id==id
                                    && !matches!(row.item.source.as_str(),""|"local"|"network"|"playlist-import") {
                                    match snapshot_metadata(row) {
                                        Ok(mut track) if track.is_object() => {
                                            track["source"]=row.item.source.clone().into();
                                            track["id"]=row.item.track_id.clone().into();
                                            self.open_table_attribute(track,gesture==Gesture::Album,cx);
                                        }
                                        Ok(_)=>{}, Err(e)=>self.report_error(e.to_string(),cx)
                                    }
                                    return;
                                },
                                Err(e)=>{self.report_error(e.to_string(),cx);return}
                            }
                        }
                        let result=db.read(|conn| {
                            let sql=if gesture==Gesture::Album {
                                "SELECT album_key FROM tracks WHERE id=?1 AND trim(album)<>''"
                            } else {
                                "SELECT artist_key FROM track_artist_credits WHERE track_id=?1 ORDER BY ord LIMIT 1"
                            };
                            let mut stmt=conn.prepare_cached(sql)?;
                            Ok(stmt.query_map([&id], |row| row.get::<_,String>(0))?.next().transpose()?)
                        });
                        match result {
                            Ok(Some(key)) => self.handle_local_action(if gesture==Gesture::Album { LocalPagesAction::OpenAlbum(key) } else {LocalPagesAction::OpenArtist(key)},cx),
                            Ok(None)=>{}, Err(e)=>self.report_error(e.to_string(),cx),
                        }
                    }
                    _ => {
                        let double=self.runtime.as_ref().is_some_and(|rt| rt.app().settings().snapshot().track_activation_mode==twilight_core::TrackActivationMode::DoubleClick);
                        let play=self.local_pages.update(cx,|page,cx| {
                        let gesture=if page.selection.managing && matches!(gesture,Gesture::Click{shift:false,..}){Gesture::Toggle}else{gesture};
                            let play=page.catalog_gesture.activate(&mut page.selection,index,gesture,double,Instant::now());
                            cx.notify(); play
                        });
                        if play {
                            if in_playlist || (self.library_view.is_some() && self.online_catalog.page.is_none()) {
                                self.play_library_index(index, self.current_library_mode(), cx);
                            } else {
                                self.handle_local_action(LocalPagesAction::PlayTrack(id), cx);
                            }
                        }
                    }
                }
            }
            LocalPagesAction::TrackClick {
                track_id,
                row_index,
                count,
                control,
                shift,
            } => {
                let in_playlist = self.local_pages.read(cx).model.route == LocalPageRoute::SongList
                    && self.local_pages.read(cx).model.detail_section
                        == LibraryDetailSection::PlaylistDetail;
                let index = if in_playlist {
                    row_index
                } else {
                    self.library_view
                        .as_ref()
                        .and_then(|view| {
                            view.lock()
                                .ok()
                                .and_then(|view| view.index_of_track(&track_id).ok().flatten())
                        })
                        .or_else(|| {
                            self.local_pages
                                .read(cx)
                                .model
                                .tracks
                                .iter()
                                .position(|t| t.id == track_id)
                        })
                };
                if let Some(index) = index {
                    self.local_pages.update(cx, |view, cx| {
                        if shift {
                            view.selection.select_range_to(index);
                        } else if control {
                            view.selection.toggle_index(index);
                        } else {
                            view.selection.select_single(index);
                        }
                        cx.notify();
                    });
                }
                let mode = self
                    .runtime
                    .as_ref()
                    .map(|runtime| runtime.app().settings().snapshot().track_activation_mode)
                    .unwrap_or_default();
                if !control
                    && !shift
                    && ((mode == twilight_core::TrackActivationMode::SingleClick && count == 1)
                        || (mode == twilight_core::TrackActivationMode::DoubleClick && count == 2))
                {
                    if in_playlist {
                        if let Some(index) = index {
                            self.play_library_index(index, self.current_library_mode(), cx);
                        }
                    } else {
                        self.handle_local_action(LocalPagesAction::PlayTrack(track_id), cx);
                    }
                }
            }
            LocalPagesAction::PlayTrack(track_id) => {
                if self.online_play(Some(&track_id),false,cx){return;}
                if let Some(view) = &self.library_view {
                    let index = view
                        .lock()
                        .map_err(|_| "曲库视图不可用".to_string())
                        .and_then(|view| view.index_of_track(&track_id).map_err(|e| e.to_string()));
                    match index {
                        Ok(Some(index)) => {
                            self.play_library_index(index, self.current_library_mode(), cx)
                        }
                        Ok(None) => {
                            self.report_error("歌曲已不在当前曲库视图中，请刷新后重试".into(), cx)
                        }
                        Err(error) => self.report_error(error, cx),
                    }
                    return;
                }
                if let Some(idx) = self
                    .shell
                    .read(cx)
                    .model
                    .queue
                    .rows
                    .iter()
                    .position(|r| r.track_id == track_id)
                {
                    self.activate_track_index(idx, cx);
                } else if let Some(idx) = self
                    .local_pages
                    .read(cx)
                    .model
                    .tracks
                    .iter()
                    .position(|t| t.id == track_id)
                {
                    self.activate_track_index(idx, cx);
                }
            }
            LocalPagesAction::OpenAlbum(album_id) => {
                if !self.is_tour_mode && self.runtime.is_some() {
                    let prev = self.current_history_entry(cx);
                    if let Err(e) = self.enter_search_library_detail(
                        LocalDetailTarget {
                            kind: twilight_core::twilight_db::collection_search::Kind::Albums,
                            id: album_id,
                        },
                        None,
                        false,
                        cx,
                    ) {
                        self.report_error(e.to_string(), cx);
                    } else {
                        self.history_back.push(prev);
                        self.history_forward.clear();
                        self.sync_shell_chrome(cx);
                    }
                    return;
                }

                self.search_library_target = None;
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_detail_facts = None);
                self.local_pages.update(cx, |lp, _| {
                    if let Some(alb) = lp.model.albums.iter().find(|a| a.id == album_id).cloned() {
                        lp.model.selected_album = Some(alb);
                        lp.model.route = LocalPageRoute::SongList;
                        lp.model.detail_section = LibraryDetailSection::AlbumDetail;
                        lp.model.song_display_mode = SongListDisplayMode::Table;
                        lp.model.search_query.clear();
                        lp.model.sort_label = "名称 A-Z".into();
                    }
                });
                self.refresh_library_view(cx);
            }
            LocalPagesAction::OpenArtist(artist_id) => {
                if !self.is_tour_mode&&self.runtime.is_some(){self.open_artist_from_grid(artist_id,true,cx);return}
                self.search_library_target = None;
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_detail_facts = None);
                self.local_pages.update(cx, |lp, _| {
                    if let Some(art) = lp.model.artists.iter().find(|a| a.id == artist_id).cloned()
                    {
                        lp.model.selected_artist = Some(art);
                        lp.model.route = LocalPageRoute::SongList;
                        lp.model.detail_section = LibraryDetailSection::ArtistDetail;
                        lp.model.song_display_mode = SongListDisplayMode::Table;
                        lp.model.search_query.clear();
                        lp.model.sort_label = "名称 A-Z".into();
                    }
                });
                self.refresh_library_view(cx);
            }
            LocalPagesAction::OpenArtistByName(name) => {
                if !self.is_tour_mode&&self.runtime.is_some(){self.open_artist_by_name(name,cx);}
                else if let Some(id)=self.local_pages.read(cx).model.artists.iter().find(|a|a.name==name).map(|a|a.id.clone()) {
                    self.handle_local_action(LocalPagesAction::OpenArtist(id),cx);
                }
            }
            LocalPagesAction::PlayAggregateAll=>{
                if let Some(i)=self.playlist_view.as_ref().and_then(|v|v.aggregate.as_ref()?.rows.iter().position(|r|!r.preference_unavailable)){self.play_library_index(i,self.current_library_mode(),cx);}
            }
            LocalPagesAction::EditAggregate(cmd)=>{
                let Some((rt,view))=self.runtime.as_ref().zip(self.playlist_view.as_ref())else{return};
                let result=twilight_core::twilight_db::aggregate_view::edit(rt.app().db(),view,cmd);
                let error=result.err().map(|e|match e{twilight_core::twilight_db::DbError::InvalidArgument(msg)=>msg,other=>other.to_string()}).unwrap_or_default();
                self.local_pages.update(cx,|p,cx|{p.aggregate_error=error;cx.notify()});
                self.refresh_library_view(cx);
            }
            LocalPagesAction::OpenPlaylist(id)=>self.open_saved_playlist(id,true,cx),
            LocalPagesAction::SetPlaylistSearch(query) => {
                self.local_pages.update(cx, |page, cx| {
                    page.model.playlist_search_query = query;
                    cx.notify();
                });
            }
            LocalPagesAction::ReorderPlaylistSelection { to_end } => {
                let Some(runtime) = self.runtime.clone() else {
                    return;
                };
                let Some(view) = self.playlist_view.clone() else {
                    return;
                };
                let selection = self.local_pages.read(cx).selection.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = tokio::task::spawn_blocking(move || {
                        use twilight_core::twilight_db::playlist_lifecycle::{
                            PlaylistOrderIntent, reorder_playlist,
                        };
                        let intent = PlaylistOrderIntent::capture(
                            runtime.app().db(),
                            &view,
                            &selection.selected_ranges,
                            to_end,
                        )?;
                        reorder_playlist(runtime.app().db(), &intent, None).map(|_| ())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                    push_event(
                        &queue,
                        AppEvent::TrackContextFinished {
                            command: "playlist-order".into(),
                            selection_lease: selection.lease_id,
                            result,
                        },
                    );
                })
                .detach();
            }
            LocalPagesAction::ImportExternalPlaylist=>self.show_importer(None,cx),
            LocalPagesAction::OpenPlaylistMigration => {
                if let Some(runtime) = &self.runtime {
                    let conflicts = twilight_core::twilight_db::playlist_migration::conflicts(
                        runtime.app().db(),
                    );
                    let mut error = runtime.app().last_legacy_sync_error().unwrap_or_default();
                    let replacements = twilight_core::twilight_db::playlist_migration::replacements(
                        runtime.app().db(),
                    );
                    let conflicts = conflicts.unwrap_or_else(|err| {
                        error = err.to_string();
                        Vec::new()
                    });
                    let replacements = replacements.unwrap_or_else(|err| {
                        error = err.to_string();
                        Vec::new()
                    });
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_migration =
                            twilight_pages::playlist_migration_dialog::MigrationDialogModel {
                                conflicts,
                                error,
                                pending: false,
                                replacements,
                            };
                        host.model.active_dialog = Some(DialogKind::PlaylistMigration);
                        cx.notify();
                    });
                }
            }
            LocalPagesAction::EditPlaylist { id, mode } => {
                let playlist = self
                    .local_pages
                    .read(cx)
                    .model
                    .playlists
                    .iter()
                    .find(|p| p.id == id)
                    .cloned();
                if let Some(playlist) = playlist {
                    self.playlist_edit_target = Some(id);
                    self.playlist_create_tracks.clear();
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_dialog_mode = mode;
                        host.model.playlist_dialog_error.clear();
                        host.model.playlist_name_input = if mode == PlaylistDialogMode::Copy {
                            format!("{} 副本", playlist.title)
                        } else {
                            playlist.title
                        };
                        host.model.active_dialog = Some(DialogKind::PlaylistAction);
                        cx.notify();
                    });
                } else {
                    self.report_error("原歌单已不存在，请刷新后重试".into(), cx);
                }
            }
            LocalPagesAction::SelectGenre(genre) => {
                self.search_library_target = None;
                self.local_pages
                    .update(cx, |lp, _| lp.model.album_detail_facts = None);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.active_genre = Some(genre);
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.detail_section = LibraryDetailSection::GenreBrowse;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.search_query.clear();
                });
                self.refresh_library_view(cx);
                self.sync_shell_chrome(cx);
            }
            LocalPagesAction::RateTrack {
                track_id,
                steps,
                token,
            } => self.handle_rate_track(track_id, steps, token, cx),
            LocalPagesAction::HomeShelfRoute(id) => self.follow_local_page_link(id, cx),
            LocalPagesAction::HomeShelfQueue{album,track,revision}=>{
                let Some(runtime)=self.runtime.clone()else{return};let sink=self.event_queue.clone();
                let seen=runtime.app().playback().try_snapshot();
                gpui_tokio::Tokio::spawn(cx,async move{let expected=clicked_playback(&runtime,seen).await;let result=runtime.play_home_shelf(album,track,revision,expected).await.map_err(|e|e.to_string());push_event(&sink,AppEvent::LocalDomainEvent(Event::AnalyticsPlayed(result)));}).detach();
            }
            LocalPagesAction::OpenImportSettings => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.active_section = SettingsSectionKey::Library;
                }
            }
            LocalPagesAction::OpenAnalyticsClear => self.open_analytics_clear_dialog(cx),
            LocalPagesAction::Analytics(a) => self.handle_analytics_action(a, cx),
            LocalPagesAction::Curation(a) => self.handle_curation_action(a, cx),
            LocalPagesAction::Maintenance(a) => self.handle_maintenance_action(a, cx),
            LocalPagesAction::OpenOnlineLogin(id)=>self.show_accounts(Some(id),false,cx),
            LocalPagesAction::ToggleDashboardCurrent(id)=>{if self.shell.read(cx).model.playback.track_id.as_ref()==Some(&id){self.toggle_play_pause(cx);}},
            LocalPagesAction::OpenOnlineConnect | LocalPagesAction::OpenPluginsTool => {
                self.set_active_tool(Some(TitleBarTool::Plugins), cx);
            }
            LocalPagesAction::TogglePlayPauseHero(track_id) => {
                let current_tid = self.shell.read(cx).model.playback.track_id.clone();
                if current_tid.as_deref() == Some(track_id.as_str())
                    || (track_id.is_empty() && current_tid.is_some())
                {
                    self.toggle_play_pause(cx);
                } else if !track_id.is_empty() {
                    self.handle_local_action(LocalPagesAction::PlayTrack(track_id), cx);
                }
            }
            LocalPagesAction::StepPlayback(delta) => self.step_track(delta, cx),
            LocalPagesAction::SeekPlaybackRatio(ratio) => self.seek_ratio(ratio, cx),
            LocalPagesAction::SetPlaybackVolume(vol) => self.set_volume(vol, cx),
            LocalPagesAction::TogglePlaybackMute => self.toggle_user_mute(cx),
            LocalPagesAction::CyclePlayMode => self.cycle_play_mode(cx),
            LocalPagesAction::TogglePlaybackFavorite(_) => self.toggle_favorite(cx),
            LocalPagesAction::OpenQueueDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = !sh.model.queue.open;
                    if sh.model.queue.open {
                        sh.model.volume_drawer_open = false;
                        sh.model.hifi.open = false;
                    }
                });
            }
            LocalPagesAction::OpenPlayingLyrics => self.set_playing_page_open(true, cx),
            LocalPagesAction::OpenAudioPanel => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = !sh.model.hifi.open;
                    if sh.model.hifi.open {
                        sh.model.queue.open = false;
                    }
                });
                self.sync_dsp_deck(cx);
            }
            LocalPagesAction::OpenNcmToplist(toplist_id) => {
                let id = toplist_id.trim();
                if id.eq_ignore_ascii_case("refresh") {
                    self.refresh_ncm_toplists_async(true, cx);
                } else {
                    self.navigate_to_page("streaming-home", cx);
                }
            }
            LocalPagesAction::NavigatePage(page_id) => {
                self.follow_local_page_link(&page_id, cx);
            }
            LocalPagesAction::ShelfMove{from,to}=>{
                if self.is_tour_mode{return}
                let Some(rt)=self.runtime.clone()else{return};
                let q=self.event_queue.clone();
                cx.background_executor().spawn(async move{
                    let result=twilight_core::twilight_db::playlist_shelf::move_card(rt.app().db(),&from,&to).map_err(|e|e.to_string());
                    push_event(&q,AppEvent::ShelfPinFinished(result));
                }).detach();
            }
            LocalPagesAction::ShelfPin{id,pinned}=>{
                if self.is_tour_mode{
                    self.local_pages.update(cx,|p,cx|{if let Some(row)=p.model.playlists.iter_mut().find(|r|r.id==id){row.pinned=pinned;cx.notify();}});
                    return;
                }
                let Some(rt)=self.runtime.clone()else{return};
                let q=self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx,async move{
                    let result=tokio::task::spawn_blocking(move||twilight_core::twilight_db::playlist_shelf::set_pinned(rt.app().db(),&id,pinned))
                        .await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                    push_event(&q,AppEvent::ShelfPinFinished(result));
                }).detach();
            }
            LocalPagesAction::CreatePlaylist { aggregate } => {
                self.playlist_edit_target = None;
                self.playlist_create_tracks.clear();
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.playlist_dialog_mode = PlaylistDialogMode::CreateLibrary;
                    dh.model.playlist_dialog_error.clear();
                    dh.model.playlist_name_input.clear();
                    dh.model.active_dialog = Some(if aggregate {
                        DialogKind::CreateAggregatePlaylist
                    } else {
                        DialogKind::PlaylistAction
                    });
                });
            }
            _ => {}
        }
    }

    pub(super) fn dispatch_local_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::ArtistIdentityLoaded {
                artist_id,
                request,
                result,
            } => {
                self.local_pages.update(cx, |page, cx| {
                    if page
                        .model
                        .selected_artist
                        .as_ref()
                        .is_some_and(|artist| artist.id == artist_id)
                        && page.model.artist_identity.request == request
                    {
                        match result {
                            Ok(model) => page.model.artist_identity = model,
                            Err(error) => {
                                page.model.artist_identity.pending = false;
                                page.model.artist_identity.review.busy = false;
                                page.model.artist_identity.review.identity_editor.saving = false;
                                page.model.artist_identity.review.identity_editor.close_comparison();
                                page.model.artist_identity.review.identity_editor.invalid = true;
                                page.model.artist_identity.error = error;
                            }
                        }
                        cx.notify();
                    }
                });
            }
            AppEvent::PlaylistMigrationFinished(result) => {
                let conflicts = self
                    .runtime
                    .as_ref()
                    .map(|runtime| {
                        twilight_core::twilight_db::playlist_migration::conflicts(
                            runtime.app().db(),
                        )
                    })
                    .transpose();
                let replacements = self
                    .runtime
                    .as_ref()
                    .map(|runtime| {
                        twilight_core::twilight_db::playlist_migration::replacements(
                            runtime.app().db(),
                        )
                    })
                    .transpose();
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.playlist_migration.pending = false;
                    host.model.playlist_migration.error = result.err().unwrap_or_default();
                    match conflicts {
                        Ok(rows) => {
                            host.model.playlist_migration.conflicts = rows.unwrap_or_default()
                        }
                        Err(error) => host.model.playlist_migration.error = error.to_string(),
                    }
                    match replacements {
                        Ok(rows) => {
                            host.model.playlist_migration.replacements = rows.unwrap_or_default()
                        }
                        Err(error) => host.model.playlist_migration.error = error.to_string(),
                    }
                    cx.notify();
                });
                self.refresh_library(cx);
            }
            AppEvent::TrackContextReady(request, x, y, result) => {
                if request == self.track_context_request {
                    match result {
                        Ok(context) => {
                            let entries = context.entries_for(twilight_ui::ActiveLocaleState::current(cx));
                            self.track_context = Some(context);
                            self.local_pages.update(cx, |view, cx| {
                                view.context_menu = Some((gpui::point(px(x), px(y)), entries));
                                cx.notify();
                            });
                        }
                        Err(error) => self.report_error(error, cx),
                    }
                }
            }
            AppEvent::TrackContextFinished {
                command,
                selection_lease,
                result,
            } => match result {
                Ok(()) => {
                    if command == "append" {
                        self.local_pages.update(cx, |page, cx| {
                            page.selection.clear_if_lease(selection_lease);
                            cx.notify();
                        });
                    }
                    if command != "append" && command != "next" {
                        self.refresh_library_preserving_selection(cx);
                    }
                }
                Err(error) => self.report_error(error, cx),
            },
            AppEvent::ShelfPinFinished(result)=>match result {
                Ok(true)=>self.refresh_playlist_shelf(cx),Ok(false)=>{},Err(error)=>self.report_error(error,cx),
            },
            AppEvent::PlaylistCreated(request, result) => {
                if request == self.playlist_create_request {
                    self.playlist_create_cancel = None;
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_save_pending = false;
                        cx.notify();
                    });
                    match result {
                        Ok(_) => {
                            if let Some((draft,lease))=self.local_domain.library_commands.draft.take(){
                                let count=draft.tracks.len();
                                self.local_pages.update(cx,|p,cx|{p.selection.clear_if_lease(lease);p.model.catalog_notice=format!("歌单已保存，已处理 {count} 首");cx.notify();});
                            }
                            self.manual_playlist_created(cx);
                            self.playlist_create_tracks.clear();
                            self.dialogs_host.update(cx, |host, cx| {
                                host.model.active_dialog = None;
                                cx.notify();
                            });
                            self.refresh_library(cx);
                        }
                        Err(error) => self.dialogs_host.update(cx, |host, cx| {
                            host.model.playlist_dialog_error = error;
                            cx.notify();
                        }),
                    }
                } else if result.is_ok() {
                    self.refresh_library(cx);
                }
            }
            AppEvent::PlaylistMutationFinished(request, mutation, result) => {
                if request == self.playlist_create_request {
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_save_pending = false;
                        cx.notify();
                    });
                    self.playlist_create_cancel = None;
                    match result {
                        Ok(_) => {
                            if matches!(mutation,twilight_core::twilight_db::playlist_lifecycle::PlaylistMutation::Delete{..}) {
                                self.local_pages.update(cx,|page,_| {
                                    if page.model.selected_playlist.as_ref().is_some_and(|p|p.id==mutation.source_id()) {
                                        page.model.selected_playlist=None;
                                        page.model.detail_section=LibraryDetailSection::Tracks;
                                        page.model.route=LocalPageRoute::Playlists;
                                    }
                                });
                            }
                            self.playlist_edit_target = None;
                            self.dialogs_host.update(cx, |host, cx| {
                                host.model.active_dialog = None;
                                host.model.playlist_dialog_error.clear();
                                cx.notify();
                            });
                            self.refresh_library(cx);
                        }
                        Err(error) => self.dialogs_host.update(cx, |host, cx| {
                            host.model.playlist_dialog_error = error;
                            cx.notify();
                        }),
                    }
                } else if result.is_ok() {
                    self.refresh_library(cx);
                }
            }
            AppEvent::AlbumAction(event) => self.finish_album_action(event, cx),
            AppEvent::AlbumRating(detail, event) => {
                let reconcile = detail && event.saved;
                self.rating_lane(detail, |s| s.finish_rating(*event, cx));
                if reconcile {
                    self.refresh_clean_rating(self.rating_generation(), cx);
                }
            }
            AppEvent::Archive(event) => self.finish_archive(*event, cx),
            AppEvent::ArchiveIdentity(event) => self.finish_archive_identity(*event, cx),
            AppEvent::Release(event) => self.finish_release(*event, cx),
            AppEvent::Versions(event) => self.finish_versions(*event, cx),
            AppEvent::AlbumTags(event) => {
                self.rating_lane(event.detail(), |s| s.finish_release_tags(*event, cx))
            }
            AppEvent::AlbumPreference(detail, event) => {
                let reconcile = detail && event.submitted.is_some();
                self.rating_lane(detail, |s| s.finish_album_preference(*event, cx));
                if reconcile {
                    self.refresh_clean_preference(cx);
                }
            }
            AppEvent::SavedPlaylistPlaybackFinished(epoch,result)=>{
                if epoch==self.saved_playlist_epoch{self.saved_playlist_cancel=None;self.local_pages.update(cx,|p,cx|{p.model.playlist_playback_pending=false;cx.notify()});if let Err(e)=result{self.report_error(e,cx);}}
            }
            AppEvent::PlaylistPlaybackFinished(result) => {
                self.local_pages.update(cx, |page, cx| {
                    page.model.playlist_playback_pending = false;
                    cx.notify();
                });
                match result {
                    Ok(()) => {
                        if let Some(runtime) = self.runtime.clone() {
                            self.project_playback(
                                &runtime,
                                &runtime.app().playback().snapshot(),
                                cx,
                            );
                        }
                    }
                    Err(error) => self.report_error(format!("播放歌单失败：{error}"), cx),
                }
            }
            AppEvent::AggregateLabels(id,labels)=>self.local_pages.update(cx,|page,cx|{if page.aggregate_view.as_ref().is_some_and(|v|v.playlist.id==id){page.aggregate_source_labels=labels;cx.notify()}}),
            _ => {}
        }
    }

    pub(super) fn handle_local_dialog_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        match action {
            DialogsAction::Versions(i) => self.handle_versions(i, cx),
            DialogsAction::AlbumRating(action) => {
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::AlbumMetadata)
                    && self.dialogs_host.read(cx).model.album_rating.is_some()
                {
                    use twilight_pages::album_rating::AlbumRatingIntent;
                    match action.intent {
                        AlbumRatingIntent::Release(g, i) => self.release_intent(g, i, cx),
                        AlbumRatingIntent::ManageVersions => self.open_release_version_manager(cx),
                        _ if self.release.editor_ready() => {
                            self.rating_lane(true, |s| s.handle_album_rating(action, cx))
                        }
                        _ => {}
                    }
                }
            }
            action @ (DialogsAction::RetryPlaylistMigration
            | DialogsAction::ResolvePlaylistMigration { .. }
            | DialogsAction::RestorePlaylistMigration(_)) => {
                if self.dialogs_host.read(cx).model.active_dialog
                    != Some(DialogKind::PlaylistMigration)
                    || self.dialogs_host.read(cx).model.playlist_migration.pending
                {
                    return;
                }
                let Some(runtime) = self.runtime.clone() else {
                    return;
                };
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.playlist_migration.pending = true;
                    host.model.playlist_migration.error.clear();
                    cx.notify();
                });
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        match action {
                            DialogsAction::RestorePlaylistMigration(id)=>twilight_core::twilight_db::playlist_migration::restore_replacement(runtime.app().db(),id)?,
                            DialogsAction::RetryPlaylistMigration => {
                                let root = runtime
                                    .app()
                                    .paths()
                                    .legacy_userdata_dir
                                    .as_ref()
                                    .ok_or_else(|| anyhow::anyhow!("未找到原版数据目录"))?;
                                runtime.app().sync_legacy_userdata_now(root)?;
                            }
                            DialogsAction::ResolvePlaylistMigration {
                                conflict,
                                use_source,
                            } => {
                                use twilight_core::twilight_db::playlist_migration::{
                                    PlaylistConflictResolution, resolve_conflict,
                                };
                                twilight_core::twilight_db::playlist_migration::migrate_from_userdata(runtime.app().db(),std::path::Path::new(&conflict.source_root))?;
                                resolve_conflict(
                                    runtime.app().db(),
                                    &conflict,
                                    if use_source {
                                        PlaylistConflictResolution::UseSource
                                    } else {
                                        PlaylistConflictResolution::KeepLocal
                                    },
                                )?;
                            }
                            _ => unreachable!(),
                        }
                        Ok(())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                    push_event(&queue, AppEvent::PlaylistMigrationFinished(result));
                })
                .detach();
            }
            DialogsAction::M1Analytics(a) => self.handle_analytics_dialog_action(a, cx),
            DialogsAction::M1Curation(a) => self.handle_curation_dialog_action(a, cx),
            DialogsAction::M1Maintenance(a) => self.handle_maintenance_dialog_action(a, cx),
            DialogsAction::M1MusicMetadataSetupChoose(enabled) => {
                self.handle_metadata_setup_choice(enabled, cx)
            }
            _ => {}
        }
    }

    pub(super) fn confirm_local_modal(&mut self, kind: DialogKind, cx: &mut Context<Self>) {
        if self.confirm_manual_create(kind, cx) || self.confirm_library_aggregate(kind,cx) { return; }
        let dm = self.dialogs_host.read(cx).model.clone();
                if kind == DialogKind::PlaylistAction
                    && dm.active_dialog == Some(kind)
                    && dm.playlist_dialog_mode == PlaylistDialogMode::CreateAlbum
                    && !self.is_tour_mode
                {
                    if !dm.playlist_save_pending && !dm.playlist_name_input.trim().is_empty() {
                        self.commit_album_playlist(dm.playlist_name_input.clone(), cx);
                    }
                    return;
                }
                if matches!(kind,DialogKind::PlaylistAction|DialogKind::CreateAggregatePlaylist) && !self.is_tour_mode {
                    if dm.active_dialog != Some(kind) {
                        return;
                    }
                    if dm.playlist_save_pending {
                        return;
                    }
                    if kind == DialogKind::PlaylistAction
                        && dm.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary
                        && dm.playlist_name_input.trim().is_empty()
                    {
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.playlist_dialog_error = "请输入歌单名称".into();
                            cx.notify();
                        });
                        return;
                    }
                    let Some(runtime) = self.runtime.clone() else {
                        self.report_error("曲库服务尚未就绪".into(), cx);
                        return;
                    };
                    if kind == DialogKind::PlaylistAction && !matches!(
                        dm.playlist_dialog_mode,
                        PlaylistDialogMode::Create | PlaylistDialogMode::CreateLibrary
                    ) && self.playlist_edit_target.is_none()
                    {
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.playlist_dialog_error =
                                "原歌单已不存在，请关闭后重试".into();
                            cx.notify();
                        });
                        return;
                    }
                    self.playlist_create_request += 1;
                    let request = self.playlist_create_request;
                    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    self.playlist_create_cancel = Some(cancel.clone());
                    let tracks = self.playlist_create_tracks.clone();
                    let queue = self.event_queue.clone();
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_save_pending = true;
                        host.model.playlist_dialog_error.clear();
                        cx.notify();
                    });
                    if kind==DialogKind::CreateAggregatePlaylist{
                        let name=dm.playlist_name_input;
                        gpui_tokio::Tokio::spawn(cx,async move{
                            let result=tokio::task::spawn_blocking(move||twilight_core::twilight_db::playlist_shelf::create_aggregate(runtime.app().db(),&name,Some(&cancel)))
                                .await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|match e{twilight_core::twilight_db::DbError::InvalidArgument(msg)=>msg,other=>other.to_string()}));
                            push_event(&queue,AppEvent::PlaylistCreated(request,result));
                        }).detach();return;
                    }
                    if !matches!(
                        dm.playlist_dialog_mode,
                        PlaylistDialogMode::Create | PlaylistDialogMode::CreateLibrary
                    ) {
                        use twilight_core::twilight_db::playlist_lifecycle::{
                            PlaylistMutation, mutate_playlist,
                        };
                        let Some(id) = self.playlist_edit_target.clone() else {
                            return;
                        };
                        let on_shelf = self.local_pages.read(cx).model.route == twilight_pages::local_pages::LocalPageRoute::Playlists;
                        let mutation = match dm.playlist_dialog_mode {
                            PlaylistDialogMode::Rename => PlaylistMutation::Rename {
                                id,
                                name: dm.playlist_name_input,
                            },
                            PlaylistDialogMode::Copy => PlaylistMutation::Copy {
                                id,
                                name: dm.playlist_name_input,
                            },
                            PlaylistDialogMode::Delete => PlaylistMutation::Delete { id },
                            PlaylistDialogMode::Create
                            | PlaylistDialogMode::CreateLibrary
                            | PlaylistDialogMode::CreateAggregateMembers
                            | PlaylistDialogMode::Move
                            | PlaylistDialogMode::CreateAlbum => {
                                unreachable!()
                            }
                        };
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let command = mutation.clone();
                            let result = tokio::task::spawn_blocking(move || {
                                if on_shelf {
                                    twilight_core::twilight_db::playlist_lifecycle::apply_shelf_mutation(runtime.app().db(), &command, Some(&cancel))
                                } else { mutate_playlist(runtime.app().db(), &command, Some(&cancel)) }
                            })
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|r| r.map_err(|e| e.to_string()));
                            push_event(
                                &queue,
                                AppEvent::PlaylistMutationFinished(request, mutation, result),
                            );
                        })
                        .detach();
                        return;
                    }
                    gpui_tokio::Tokio::spawn(cx,async move {
                        let result=tokio::task::spawn_blocking(move||twilight_core::twilight_db::personal::append_tracks_to_manual_playlist_cancellable(runtime.app().db(),None,&dm.playlist_name_input,&tracks,Some(&cancel))).await.map_err(|error|error.to_string()).and_then(|result|result.map(|(id,_)|id).map_err(|error|error.to_string()));
                        push_event(&queue,AppEvent::PlaylistCreated(request,result));
                    }).detach();
                    return;
                }
        if kind == DialogKind::ListeningStatsClear && self.confirm_analytics_clear(cx) {
            return;
        }
        if matches!(kind, DialogKind::Import | DialogKind::TrackInfo)
            && self.confirm_curation_modal(kind, cx)
        {
            return;
        }
        if matches!(kind, DialogKind::LibraryInbox | DialogKind::LibraryLoudness)
            && self.confirm_maintenance_modal(kind, cx)
        {
            return;
        }
        self.dialogs_host
            .update(cx, |dh, _| dh.model.active_dialog = None);
        match kind {
                    DialogKind::QueueSavePlaylist
                    | DialogKind::PlaylistAction
                    | DialogKind::CreateAggregatePlaylist => {
                        let name = dm.playlist_name_input.trim().to_string();
                        if !name.is_empty() {
                            let track_count = self.shell.read(cx).model.queue.rows.len();
                            let cover = self.shell.read(cx).model.playback.cover_url.clone();
                            let is_agg = kind == DialogKind::CreateAggregatePlaylist;
                            self.local_pages.update(cx, |lp, _| {
                                lp.model.playlists.push(PlaylistCardItem {
                                    pinned:false,
                                    external_source_label: None,
                                    id: format!("pl-{}", now_epoch_ms()),
                                    title: name,
                                    track_count,
                                    is_aggregate: is_agg,
                                    rule_summary: is_agg.then(|| "Smart Aggregate Rule".into()),
                                    cover_url: cover,
                                });
                            });
                        }
                    }
                    DialogKind::ListeningStatsClear => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.analytics.total_plays = 0;
                            lp.model.analytics.total_minutes = 0;
                            lp.model.analytics.distinct_tracks = 0;
                            lp.model.analytics.streak_days = 0;
                            lp.model.analytics.top_artists.clear();
                            lp.model.analytics.top_tracks.clear();
                            lp.model.analytics.daily_activity_minutes.clear();
                            lp.model.analytics_v2.total_seconds = 0.0;
                            lp.model.analytics_v2.total_plays = 0;
                            lp.model.analytics_v2.distinct_tracks = 0;
                            lp.model.analytics_v2.favorite_track = None;
                            lp.model.analytics_v2.formats.clear();
                            lp.model.analytics_v2.rhythm_summary = None;
                            lp.model.analytics_v2.footprint_days.clear();
                            lp.model.analytics_v2.footprint_active_days = 0;
                            lp.model.analytics_v2.footprint_longest_streak = 0;
                            lp.model.analytics_v2.footprint_best_day = None;
                            lp.model.analytics_v2.ranked_tracks.clear();
                            lp.model.analytics_v2.ranked_artists.clear();
                            cx.notify();
                        });
                    }
            _ => {}
        }
    }
}

#[cfg(test)]
mod ncm_toplists_state_tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn ncm_toplists_refresh_dedupes_cancels_on_force_and_rejects_stale_generations() {
        let mut state = DomainState::default();

        // First non-forced load starts generation 1.
        let (gen1, cancel1) = state
            .begin_ncm_toplists_refresh(false, false)
            .expect("first refresh starts");
        assert_eq!(gen1, 1);
        assert!(!cancel1.load(Ordering::Acquire));

        // Concurrent non-forced refresh is deduped.
        assert!(state.begin_ncm_toplists_refresh(false, false).is_none());

        // Forced refresh cancels gen1 and advances to gen2.
        let (gen2, cancel2) = state
            .begin_ncm_toplists_refresh(true, false)
            .expect("forced refresh supersedes in-flight load");
        assert_eq!(gen2, 2);
        assert!(cancel1.load(Ordering::Acquire), "prior cancel flag must be raised");
        assert!(!cancel2.load(Ordering::Acquire));

        // Stale gen1 completion is rejected; gen2 completion clears in-flight state.
        assert!(!state.finish_ncm_toplists_refresh(gen1));
        assert!(state.finish_ncm_toplists_refresh(gen2));

        // Immediate non-forced refresh with cached cards is throttled within TTL, while force runs.
        assert!(state.begin_ncm_toplists_refresh(false, true).is_none());
        let (gen3, _) = state
            .begin_ncm_toplists_refresh(true, true)
            .expect("forced refresh bypasses cache TTL");
        assert_eq!(gen3, 3);
    }
}
