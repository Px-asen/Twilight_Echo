use crate::app_controller::*;
use super::Event;
use std::collections::HashMap;
use twilight_core::utc_day_key_from_epoch_ms;
use twilight_pages::dialogs::analytics_clear::{AnalyticsClearAction, AnalyticsClearModel, ClearPreset};
use twilight_pages::local_pages::{
    AnalyticsAction, AnalyticsV2Model, LibraryTrackItem, ListeningAnalyticsModel, LocalPagesViewModel,
};

#[derive(Debug, Clone)]
pub struct AnalyticsRefreshPayload {
    pub analytics: ListeningAnalyticsModel,
    pub analytics_v2: AnalyticsV2Model,
    pub recent_tracks: Option<Vec<LibraryTrackItem>>,
}

pub(super) fn apply_analytics_refresh(
    model: &mut LocalPagesViewModel,
    payload: AnalyticsRefreshPayload,
) {
    let clear_notice = model.analytics_v2.clear_notice.clone();
    let rankings_tab = model.analytics_v2.rankings_tab;
    model.analytics = payload.analytics;
    model.analytics_v2 = payload.analytics_v2;
    model.analytics_v2.clear_notice = clear_notice;
    model.analytics_v2.rankings_tab = rankings_tab;
    if let Some(recent) = payload.recent_tracks {
        model.recent_tracks = recent;
    }
}

impl TwilightDesktopApp {
    pub(crate) fn refresh_analytics_async(&mut self, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            self.local_domain.analytics_in_flight = false;
            cx.notify();
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.local_domain.analytics_in_flight = false;
            return;
        };
        let (rhythm_range_days, rankings_sort, recent_scope, route) = {
            let m = &self.local_pages.read(cx).model;
            (
                m.analytics_v2.rhythm_range_days,
                m.analytics_v2.rankings_sort,
                m.recent_scope,
                m.route,
            )
        };
        let generation = self.local_domain.begin_analytics_refresh();
        let refresh_recent = route == LocalPageRoute::RecentPlayback
            || recent_scope == twilight_core::RecentScope::All;
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || -> anyhow::Result<AnalyticsRefreshPayload> {
                let mut model = LocalPagesViewModel {
                    route,
                    recent_scope,
                    ..Default::default()
                };
                model.analytics_v2.rhythm_range_days = rhythm_range_days;
                model.analytics_v2.rankings_sort = rankings_sort;
                crate::library_projection::populate_analytics(&runtime, &mut model)?;
                let recent_tracks = if refresh_recent {
                    crate::library_projection::populate_recent(&runtime, &mut model)?;
                    Some(model.recent_tracks)
                } else {
                    None
                };
                Ok(AnalyticsRefreshPayload {
                    analytics: model.analytics,
                    analytics_v2: model.analytics_v2,
                    recent_tracks,
                })
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::AnalyticsLoaded { generation, result }),
            );
        })
        .detach();
    }

    pub(super) fn handle_analytics_action(
        &mut self,
        action: AnalyticsAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            AnalyticsAction::SetRhythmRange(days) => {
                let normalized = match days {
                    0 => 0,
                    7 => 7,
                    90 => 90,
                    _ => 30,
                };
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.analytics_v2.rhythm_range_days = normalized;
                    cx.notify();
                });
                self.refresh_analytics_async(cx);
            }
            AnalyticsAction::SetRankingsTab(tab) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.analytics_v2.rankings_tab = tab;
                    cx.notify();
                });
            }
            AnalyticsAction::SetRankingsSort(sort) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.analytics_v2.rankings_sort = sort;
                    cx.notify();
                });
                self.refresh_analytics_async(cx);
            }
            AnalyticsAction::OpenProviderArtist(provider,name) => {
                let primary = name.split(" / ").next().unwrap_or("").trim().to_owned();
                if primary.is_empty() {return;}
                self.navigate_to_page("search",cx);
                {
                    let mut shared=self.shared.lock().unwrap_or_else(|e|e.into_inner());
                    let m=&mut shared.streaming;
                    m.search_kind=twilight_shell::hub_pages::StreamingSearchKind::Artists;
                    m.search_query=primary; m.search_source_filter=provider; m.search_status.offset=0;
                }
                self.start_search_page(false,cx);
                self.local_domain.analytics_artist_request=Some(self.search_request);
            }
            AnalyticsAction::Refresh => self.refresh_analytics_async(cx),
            AnalyticsAction::OpenArtist(artist_key) => {
                if !self.is_tour_mode && self.runtime.is_some() {
                    self.open_artist_from_grid(artist_key, true, cx);
                } else {
                    self.handle_local_action(LocalPagesAction::OpenArtist(artist_key), cx);
                }
            }
            AnalyticsAction::PlayTrack(id) => self.play_analytics_track(id, cx),
            AnalyticsAction::PlayRanking => self.play_analytics_ranking(cx),
        }
    }

    fn play_analytics_track(&mut self, id: String, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            let idx = self
                .local_pages
                .read(cx)
                .model
                .tracks
                .iter()
                .position(|t| t.id == id)
                .unwrap_or(0);
            self.activate_track_index(idx, cx);
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if runtime.app().playback().native().is_none() {
            self.report_error("音频引擎不可用，无法开始播放".into(), cx);
            return;
        }
        self.start_analytics_queue(runtime, vec![id], true, cx);
    }

    fn play_analytics_ranking(&mut self, cx:&mut Context<Self>) {
        if self.is_tour_mode { self.activate_track_index(0,cx);return; }
        let Some(rt)=self.runtime.clone() else {return;};
        if rt.app().playback().native().is_none(){self.report_error("音频引擎不可用，无法开始播放".into(),cx);return;}
        let keys=self.local_pages.read(cx).model.analytics_v2.ranked_tracks.iter().filter(|r|r.resolved_track_id.is_some()).map(|r|r.stat_key.clone()).collect();
        self.start_analytics_queue(rt,keys,false,cx);
    }

    fn start_analytics_queue(&self,rt:Arc<TwilightRuntime>,keys:Vec<String>,single:bool,cx:&mut Context<Self>){
        let queue=self.event_queue.clone();
        let seen=rt.app().playback().try_snapshot();
        gpui_tokio::Tokio::spawn(cx,async move {
            let expected=clicked_playback(&rt,seen).await;
            let result=rt.play_listening_selection(keys,single,expected).await.map_err(|e|e.to_string());
            push_event(&queue,AppEvent::LocalDomainEvent(Event::AnalyticsPlayed(result)));
        }).detach();
    }

    fn build_analytics_clear_model(
        runtime: &TwilightRuntime,
        existing_preset: ClearPreset,
    ) -> anyhow::Result<AnalyticsClearModel> {
        let today_utc =
            utc_day_key_from_epoch_ms(crate::library_projection::current_analytics_anchor_ms());
        let (revision, daily_totals, day_track_pairs, recorded, undated) = runtime.app().db().read(|conn| {
            let tx=conn.unchecked_transaction()?;
            let revision=tx.query_row("SELECT revision FROM browse_revisions WHERE scope='statistics'",[],|r|r.get::<_,i64>(0))?;
            let mut totals: HashMap<String, f64> = HashMap::new();
            let mut pairs: Vec<(String, String)> = Vec::new();
            let mut stmt = tx.prepare(
                "SELECT day_key, stat_key, seconds FROM listening_daily_stats WHERE seconds > 0.0 OR plays > 0",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })? {
                let (day_key, stat_key, sec) = row?;
                if sec.is_finite() && sec > 0.0 {
                    *totals.entry(day_key.clone()).or_insert(0.0) += sec;
                }
                pairs.push((day_key, stat_key));
            }
            drop(stmt);
            let recorded=twilight_core::twilight_db::personal::preview_listening_stats_on(&tx,None,None)?;
            let undated=twilight_core::twilight_db::personal::preview_listening_stats_on(&tx,None,Some(&today_utc))?.has_undated_tracks;
            tx.commit()?;
            Ok((revision, totals, pairs, recorded, undated))
        })?;
        Ok(AnalyticsClearModel {
            preset: existing_preset,
            revision: Some(revision),
            custom_start: utc_day_key_from_epoch_ms((twilight_core::epoch_days_from_day_key(&today_utc).expect("valid UTC anchor")-6)*86_400_000),
            custom_end: today_utc.clone(),
            today_utc,
            daily_totals,
            day_track_pairs,
            total_seconds_all: recorded.seconds,
            total_track_count: recorded.track_count,
            has_undated_tracks: undated,
            busy: false,
            error: String::new(),
        })
    }

    /// A playing track can update history while the confirmation is open. Refresh the
    /// preview without resetting the chosen/custom dates or ever resubmitting a delete.
    pub(super) fn refresh_open_clear_preview(&mut self,cx:&mut Context<Self>) {
        let view=&self.dialogs_host.read(cx).model;
        if view.active_dialog!=Some(DialogKind::ListeningStatsClear) || view.analytics_clear.busy {return;}
        let Some(rt)=self.runtime.as_ref() else{return;};
        let ac=&view.analytics_clear;
        let latest=rt.app().db().read(|c|Ok(c.query_row("SELECT revision FROM browse_revisions WHERE scope='statistics'",[],|r|r.get::<_,i64>(0))?));
        if latest.ok()==ac.revision && ac.revision.is_some(){return;}
        let loaded=Self::build_analytics_clear_model(rt,ac.preset);
        self.dialogs_host.update(cx,|dh,cx|{
            let ac=&mut dh.model.analytics_clear;
            match loaded {
                Ok(mut current)=>{
                    current.custom_start=ac.custom_start.clone();current.custom_end=ac.custom_end.clone();
                    current.error=ac.error.clone();*ac=current;
                }
                Err(e)=>{ac.revision=None;ac.error=format!("无法读取聆听记录：{e}");}
            }
            cx.notify();
        });
    }

    pub(super) fn open_analytics_clear_dialog(&mut self, cx: &mut Context<Self>) {
        let existing_preset = ClearPreset::Days7;
        if !self.is_tour_mode {
            let Some(runtime) = self.runtime.clone() else {return;};
            match Self::build_analytics_clear_model(&runtime, existing_preset) {
                Ok(hydrated) => self.dialogs_host.update(cx, |dh,cx| {
                    dh.model.analytics_clear=hydrated;
                    dh.model.active_dialog=Some(DialogKind::ListeningStatsClear);
                    cx.notify();
                }),
                Err(e) => self.report_error(format!("无法读取聆听记录：{e}"),cx),
            }
            return;
        }
        let today = utc_day_key_from_epoch_ms(crate::library_projection::current_analytics_anchor_ms());
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.analytics_clear.today_utc = today.clone();
            if dh.model.analytics_clear.custom_start.is_empty() {
                dh.model.analytics_clear.custom_start = today.clone();
            }
            if dh.model.analytics_clear.custom_end.is_empty() {
                dh.model.analytics_clear.custom_end = today;
            }
            dh.model.analytics_clear.busy = false;
            dh.model.analytics_clear.error.clear();
            dh.model.active_dialog = Some(DialogKind::ListeningStatsClear);
            cx.notify();
        });
    }

    pub(super) fn confirm_analytics_clear(&mut self, cx: &mut Context<Self>) -> bool {
        if self.is_tour_mode {
            return false;
        }
        let Some(runtime) = self.runtime.clone() else {
            return false;
        };
        let clear_model = self.dialogs_host.read(cx).model.analytics_clear.clone();
        if clear_model.busy {
            return true;
        }
        let (start_day, end_day) = match clear_model.resolved_range() {
            Ok(pair) => pair,
            Err(msg) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.analytics_clear.error = msg;
                    cx.notify();
                });
                return true;
            }
        };
        if !clear_model.can_clear() {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.analytics_clear.error = "此范围没有可清除的记录。".into();
                cx.notify();
            });
            return true;
        }
        let Some(revision)=clear_model.revision else {self.report_error("请重新打开统计预览。".into(),cx);return true;};
        let is_all = clear_model.preset == ClearPreset::All;
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.analytics_clear.busy = true;
            dh.model.analytics_clear.error.clear();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = tokio::task::spawn_blocking(move || {
                runtime
                    .app()
                    .stats()
                    .clear_range_guarded(start_day.as_deref(), end_day.as_deref(), Some(revision))
                    .map_err(|e|match e {twilight_core::CoreError::Db(twilight_core::twilight_db::DbError::StaleRevision{..}) => "聆听记录已更新，请核对新预览后再确认。".to_string(), other=>other.to_string()})
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            let notice = match &res {
                Ok(_) if is_all => "已清除全部听歌统计数据。".to_string(),
                Ok(n) => format!("已清除所选范围的听歌统计（更新 {n} 条每日记录）。"),
                Err(_) => String::new(),
            };
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::AnalyticsCleared {
                    notice,
                    result: res.map(|_| ()),
                }),
            );
        })
        .detach();
        true
    }

    pub(super) fn handle_analytics_dialog_action(
        &mut self,
        action: AnalyticsClearAction,
        cx: &mut Context<Self>,
    ) {
        self.dialogs_host.update(cx, |dh, cx| {
            match action {
                AnalyticsClearAction::SelectPreset(preset) => {
                    dh.model.analytics_clear.preset = preset;
                }
                AnalyticsClearAction::SetCustomStart(v) => {
                    dh.model.analytics_clear.custom_start = v;
                }
                AnalyticsClearAction::SetCustomEnd(v) => {
                    dh.model.analytics_clear.custom_end = v;
                }
            }
            dh.model.analytics_clear.error.clear();
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_controller::local_actions_controller::DomainState;
    use twilight_pages::local_pages::{AnalyticsRankingsSort, AnalyticsRankingsTab};

    #[test]
    fn analytics_loaded_preserves_rankings_tab_clear_notice_and_rejects_stale_generations() {
        let mut domain = DomainState::default();
        let mut model = LocalPagesViewModel::default();
        model.analytics_v2.rankings_tab = AnalyticsRankingsTab::Artists;
        model.analytics_v2.rhythm_range_days = 90;
        model.analytics_v2.rankings_sort = AnalyticsRankingsSort::Plays;
        model.analytics_v2.clear_notice = Some("已清除 2026-11-22 记录".into());

        // Start poll gen 1 (stale 30-day / Seconds response), then user switches to 90-day / Plays (gen 2).
        let gen1 = domain.begin_analytics_refresh();
        let gen2 = domain.begin_analytics_refresh();
        assert_eq!(gen1, 1);
        assert_eq!(gen2, 2);

        let mut stale_v2 = AnalyticsV2Model::default();
        stale_v2.rhythm_range_days = 30;
        stale_v2.rankings_sort = AnalyticsRankingsSort::Seconds;
        stale_v2.total_seconds = 10.0;
        let stale_payload = AnalyticsRefreshPayload {
            analytics: ListeningAnalyticsModel::default(),
            analytics_v2: stale_v2,
            recent_tracks: None,
        };

        // Stale gen 1 arrives first -> must be ignored without clearing in-flight or clobbering UI state.
        assert!(!domain.finish_analytics_refresh(gen1));
        assert!(domain.analytics_in_flight);
        assert_eq!(model.analytics_v2.rhythm_range_days, 90);
        assert_eq!(model.analytics_v2.rankings_sort, AnalyticsRankingsSort::Plays);
        assert_eq!(model.analytics_v2.rankings_tab, AnalyticsRankingsTab::Artists);
        let _ = stale_payload;

        // Current gen 2 arrives with default rankings_tab (Tracks) and clear_notice (None).
        let mut fresh_v2 = AnalyticsV2Model::default();
        fresh_v2.rhythm_range_days = 90;
        fresh_v2.rankings_sort = AnalyticsRankingsSort::Plays;
        fresh_v2.rankings_tab = AnalyticsRankingsTab::Tracks;
        fresh_v2.clear_notice = None;
        fresh_v2.total_seconds = 42.0;
        let fresh_payload = AnalyticsRefreshPayload {
            analytics: ListeningAnalyticsModel {
                total_plays: 3,
                ..Default::default()
            },
            analytics_v2: fresh_v2,
            recent_tracks: None,
        };

        assert!(domain.finish_analytics_refresh(gen2));
        assert!(!domain.analytics_in_flight);
        apply_analytics_refresh(&mut model, fresh_payload);

        assert_eq!(model.analytics.total_plays, 3);
        assert!((model.analytics_v2.total_seconds - 42.0).abs() < 1e-6);
        assert_eq!(model.analytics_v2.rhythm_range_days, 90);
        assert_eq!(model.analytics_v2.rankings_sort, AnalyticsRankingsSort::Plays);
        assert_eq!(
            model.analytics_v2.rankings_tab,
            AnalyticsRankingsTab::Artists,
            "AnalyticsLoaded must preserve active ListeningRankings tab"
        );
        assert_eq!(
            model.analytics_v2.clear_notice.as_deref(),
            Some("已清除 2026-11-22 记录")
        );
    }
}
