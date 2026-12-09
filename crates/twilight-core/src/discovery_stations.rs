use super::*;
use crate::{PlaybackCoordinatorState, PlaybackTransportState};
use std::{collections::HashSet, sync::atomic::Ordering, time::Duration};
impl TwilightRuntime {
    async fn station_candidates(
        &self,
        ctx: &DiscoveryContext,
        radar: bool,
        explicit: Option<&str>,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        let p = ctx.provider()?;
        let method = if radar {
            "fetchPrivateContent"
        } else {
            "fetchPersonalFm"
        };
        let locale = self.app.resolved_locale();
        let response = self.discovery_read(ctx, method, &[], cancel).await?;
        let mut seen = HashSet::new();
        let mut tracks = Vec::new();
        for mut t in array_for(
            response,
            crate::i18n::pick(locale, "个性化歌曲", "personalized tracks"),
            locale,
        )? {
            if !t["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && seen.insert(id.to_owned()))
            {
                continue;
            }
            t["source"] = p.id.clone().into();
            t["filePath"] = "".into();
            t["streamUrl"] = Value::Null;
            tracks.push(t);
        }
        self.filter_automatic_candidates(tracks, explicit).await
    }
    async fn filter_automatic_candidates(
        &self,
        tracks: Vec<Value>,
        explicit: Option<&str>,
    ) -> CoreResult<Vec<Value>> {
        let db = self.app.db().clone();
        let explicit = explicit.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            for part in tracks.chunks(200) {
                let allow = twilight_db::music_preferences::automatic_eligibility(&db, part)?;
                out.extend(
                    part.iter()
                        .zip(allow)
                        .filter(|(v, a)| *a || explicit.as_deref().is_some_and(|id| v["id"] == id))
                        .map(|(v, _)| v.clone()),
                );
            }
            Ok(out)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
    async fn heart_intelligence_batch(
        &self,
        ctx: &DiscoveryContext,
        playlist_id: &Value,
        seed_song_id: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        let p = ctx.provider()?;
        let response = self
            .discovery_read(
                ctx,
                "fetchIntelligenceList",
                &[json!({
                    "songId": seed_song_id,
                    "playlistId": playlist_id,
                    "startSongId": seed_song_id,
                    "count": 20
                })],
                cancel,
            )
            .await?;
        let locale = self.app.resolved_locale();
        let mut seen = HashSet::new();
        let mut tracks = Vec::new();
        for mut t in array_for(
            response,
            crate::i18n::pick(locale, "心动模式推荐歌曲", "Heart Mode tracks"),
            locale,
        )? {
            if !t["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && seen.insert(id.to_owned()))
            {
                continue;
            }
            t["source"] = p.id.clone().into();
            t["filePath"] = "".into();
            t["streamUrl"] = Value::Null;
            tracks.push(t);
        }
        self.filter_automatic_candidates(tracks, None).await
    }
    pub async fn start_heart_mode(
        self: &Arc<Self>,
        preferred_provider: Option<String>,
        selected_song_id: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let ctx = Arc::new(
            self.discovery_context(DiscoveryKind::Home, preferred_provider, cancel.clone())
                .await?,
        );
        if !ctx.logged_in {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先登录音源账号后再开启心动模式",
                    "Please sign in to your provider account before starting Heart Mode",
                )
                .into(),
            ));
        }
        let p = ctx.provider()?.clone();
        if !ctx.supports("fetchIntelligenceList") {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前音源不支持心动模式",
                    "Current audio source does not support Heart Mode",
                )
                .into(),
            ));
        }
        let lib = self
            .discovery_read(&ctx, "fetchUserLibrary", &[], &cancel)
            .await?;
        let liked_card = if lib["likedPlaylist"].is_object() {
            lib["likedPlaylist"].clone()
        } else {
            lib["likedPlaylists"]
                .as_array()
                .and_then(|a| a.first())
                .cloned()
                .unwrap_or(Value::Null)
        };
        let playlist_id = liked_card["id"].clone();
        if playlist_id.is_null() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "无法获取“我喜欢的音乐”歌单",
                    "Unable to fetch the Liked Music playlist",
                )
                .into(),
            ));
        }
        let page = self
            .discovery_read(&ctx, "fetchLikedTracksPage", &[0.into(), 50.into(), false.into()], &cancel)
            .await?;
        let raw_liked = page["tracks"].as_array().cloned().unwrap_or_default();
        let mut liked_candidates = Vec::new();
        let mut seen = HashSet::new();
        for mut t in raw_liked {
            if !t["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && seen.insert(id.to_owned()))
            {
                continue;
            }
            t["source"] = p.id.clone().into();
            t["filePath"] = "".into();
            t["streamUrl"] = Value::Null;
            liked_candidates.push(t);
        }
        let liked_filtered = self
            .filter_automatic_candidates(liked_candidates, selected_song_id.as_deref())
            .await?;
        let chosen = if let Some(ref sid) = selected_song_id {
            liked_filtered
                .iter()
                .find(|v| v["id"] == *sid || v["sourceTrackId"] == *sid)
                .or_else(|| liked_filtered.first())
                .cloned()
        } else {
            liked_filtered.first().cloned()
        };
        let seed_song_id = chosen
            .as_ref()
            .and_then(|t| {
                t["ncmSongId"]
                    .as_u64()
                    .map(Value::from)
                    .or_else(|| (!t["sourceTrackId"].is_null()).then(|| t["sourceTrackId"].clone()))
                    .or_else(|| (!t["id"].is_null()).then(|| t["id"].clone()))
            })
            .or_else(|| {
                selected_song_id.as_deref().map(|s| {
                    s.parse::<u64>()
                        .map(Value::from)
                        .unwrap_or_else(|_| Value::String(s.to_owned()))
                })
            })
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "“我喜欢的音乐”中暂无可用歌曲",
                        "No playable tracks in Liked Music",
                    )
                    .into(),
                )
            })?;
        let mut rows = self
            .heart_intelligence_batch(&ctx, &playlist_id, &seed_song_id, &cancel)
            .await?;
        if rows.is_empty() {
            rows = liked_filtered;
        }
        if rows.is_empty() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "心动模式暂无推荐歌曲",
                    "No Heart Mode tracks available",
                )
                .into(),
            ));
        }
        let mut window = self.open_discovery_section(&ctx, &rows, &cancel).await?;
        let token = json!({
            "key": "heart",
            "provider": p.id,
            "plugin": p.plugin_id,
            "principal": ctx.principal,
            "playlistId": playlist_id
        });
        window.scope.station = Some(token.clone());
        let first_id = rows[0]["id"].as_str().unwrap_or_default().to_owned();
        let result = self
            .play_browse_recording(
                window.scope.clone(),
                0,
                first_id,
                json!({}),
                false,
                cancel,
            )
            .await;
        let _ = self.close_provider_browse(&window.scope).await;
        let state = result?;
        if let Some(w) = &state.window {
            self.observe_discovery_station(Some(ctx), token, w.queue.id.clone());
        }
        Ok(state)
    }
    pub async fn discovery_station_batch(
        &self,
        ctx: &DiscoveryContext,
        radar: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        self.station_candidates(ctx, radar, None, cancel).await
    }
    pub async fn start_discovery_station(
        self: &Arc<Self>,
        ctx: Arc<DiscoveryContext>,
        radar: bool,
        selected: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let mut rows = self
            .station_candidates(&ctx, radar, selected.as_deref(), &cancel)
            .await?;
        if rows.is_empty() && radar && ctx.supports("fetchPersonalFm") {
            rows = self
                .station_candidates(&ctx, false, selected.as_deref(), &cancel)
                .await?
        }
        let index = if let Some(id) = &selected {
            rows.iter().position(|v| v["id"] == *id)
        } else {
            (!rows.is_empty()).then_some(0)
        }
        .ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "选中的推荐歌曲暂不可用",
                    "Selected recommended track is unavailable",
                )
                .into(),
            )
        })?;
        let mut window = self.open_discovery_section(&ctx, &rows, &cancel).await?;
        let p = ctx.provider()?;
        let token = json!({"key":if radar{"radar"}else{"fm"},"provider":p.id,"plugin":p.plugin_id,"principal":ctx.principal});
        window.scope.station = Some(token.clone());
        let result = self
            .play_browse_recording(
                window.scope.clone(),
                index,
                rows[index]["id"].as_str().unwrap().into(),
                json!({}),
                false,
                cancel,
            )
            .await;
        let _ = self.close_provider_browse(&window.scope).await;
        let state = result?;
        if let Some(w) = &state.window {
            self.observe_discovery_station(Some(ctx), token, w.queue.id.clone());
        }
        Ok(state)
    }
    pub(in crate::hub) fn restore_discovery_station(&self) -> CoreResult<()> {
        let Some(w) = self
            .app
            .playback()
            .snapshot()
            .window
            .filter(|w| w.queue.source_kind == "streaming")
        else {
            return Ok(());
        };
        let raw: Option<String> = self.app.db().read(|c| {
            use rusqlite::OptionalExtension;
            Ok(c.query_row(
                "SELECT source_meta_json FROM queues WHERE id=?1",
                [&w.queue.id],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        if let Some(station) = raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v.get("personalized").cloned())
            .filter(|v| matches!(v["key"].as_str(), Some("radar" | "fm" | "heart")))
        {
            self.observe_discovery_station(None, station, w.queue.id);
        }
        Ok(())
    }
    fn observe_discovery_station(
        &self,
        mut context: Option<Arc<DiscoveryContext>>,
        token: Value,
        id: String,
    ) {
        let weak = self.weak.clone();
        let radar = token["key"] == "radar";
        let task = tokio::spawn(async move {
            let mut retry = Duration::ZERO;
            loop {
                tokio::time::sleep(if retry.is_zero() {
                    Duration::from_millis(800)
                } else {
                    retry
                })
                .await;
                retry = Duration::ZERO;
                let Some(rt) = weak.upgrade() else { break };
                if rt.metadata_stopped.load(Ordering::Acquire) {
                    break;
                }
                let Some(state) = rt.app.playback().try_snapshot() else {
                    continue;
                };
                let Some(w) = state.window.filter(|w| w.queue.id == id) else {
                    break;
                };
                if state.clock.state != PlaybackTransportState::Playing
                    || w.queue
                        .total
                        .saturating_sub((w.queue.index + 1).max(0) as usize)
                        >= 3
                {
                    continue;
                }
                if context.is_none() {
                    let Some(provider) = token["provider"].as_str() else {
                        break;
                    };
                    let Ok(c) = rt
                        .discovery_context(
                            DiscoveryKind::Home,
                            Some(provider.to_owned()),
                            Arc::new(AtomicBool::new(false)),
                        )
                        .await
                    else {
                        retry = Duration::from_secs(15);
                        continue;
                    };
                    if !c.logged_in
                        || c.active
                            .as_ref()
                            .is_none_or(|p| p.id != provider || p.plugin_id != token["plugin"])
                        || c.principal != token["principal"]
                    {
                        break;
                    }
                    context = Some(Arc::new(c));
                }
                let ctx = context.as_ref().expect("station context established");
                if !rt
                    .plugin_manager
                    .browse_identity(&ctx.provider().expect("station source").id)
                    .await
                    .ok()
                    .flatten()
                    .is_some_and(|(_, stamp)| stamp == ctx.stamp)
                {
                    break;
                }
                let mut added = 0;
                if token["key"] == "heart" {
                    let seed_val = w
                        .current
                        .as_ref()
                        .and_then(|cur| {
                            cur.snapshot_json.as_deref().and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                                .as_ref()
                                .and_then(|s| {
                                    s["ncmSongId"]
                                        .as_u64()
                                        .map(Value::from)
                                        .or_else(|| {
                                            (!s["sourceTrackId"].is_null())
                                                .then(|| s["sourceTrackId"].clone())
                                        })
                                })
                                .or_else(|| {
                                    cur.track_id
                                        .strip_prefix("ncm:")
                                        .and_then(|id| id.parse::<u64>().ok())
                                        .map(Value::from)
                                })
                                .or_else(|| Some(Value::String(cur.track_id.clone())))
                        })
                        .unwrap_or(Value::Null);
                    let playlist_id = &token["playlistId"];
                    if !seed_val.is_null() && !playlist_id.is_null() {
                        match rt
                            .heart_intelligence_batch(ctx, playlist_id, &seed_val, &rt.metadata_stopped)
                            .await
                        {
                            Ok(tracks) => {
                                let Some(p) = ctx.active.as_ref() else { return };
                                let q = super::super::ncm_quality_str(
                                    rt.app.settings().snapshot().ncm_playback_quality,
                                );
                                if let Ok(rows) = tracks
                                    .iter()
                                    .map(|v| {
                                        super::super::provider_audio::queue_item(v, &p.id, &p.plugin_id, q)
                                    })
                                    .collect::<CoreResult<Vec<_>>>()
                                {
                                    let app = rt.app.clone();
                                    let queue = id.clone();
                                    if let Ok(Ok(n)) = tokio::task::spawn_blocking(move || {
                                        app.playback().extend_discovery_station(&queue, rows)
                                    })
                                    .await
                                    {
                                        added += n;
                                    }
                                }
                            }
                            Err(_) => retry = Duration::from_secs(15),
                        }
                    }
                    if added == 0 {
                        retry = Duration::from_secs(15);
                    }
                    continue;
                }
                for method_radar in std::iter::once(radar)
                    .chain((radar && ctx.supports("fetchPersonalFm")).then_some(false))
                {
                    let tracks = match rt
                        .station_candidates(ctx, method_radar, None, &rt.metadata_stopped)
                        .await
                    {
                        Ok(v) => v,
                        Err(_) => {
                            retry = Duration::from_secs(15);
                            break;
                        }
                    };
                    let Some(p) = ctx.active.as_ref() else { return };
                    let q = super::super::ncm_quality_str(
                        rt.app.settings().snapshot().ncm_playback_quality,
                    );
                    let rows = tracks
                        .iter()
                        .map(|v| {
                            super::super::provider_audio::queue_item(v, &p.id, &p.plugin_id, q)
                        })
                        .collect::<CoreResult<Vec<_>>>();
                    let Ok(rows) = rows else {
                        retry = Duration::from_secs(15);
                        break;
                    };
                    let app = rt.app.clone();
                    let queue = id.clone();
                    let outcome = tokio::task::spawn_blocking(move || {
                        app.playback().extend_discovery_station(&queue, rows)
                    })
                    .await;
                    match outcome {
                        Ok(Ok(n)) => {
                            added += n;
                            if added > 0 {
                                break;
                            }
                        }
                        _ => return,
                    } // Never replay an ambiguous write.
                }
                if added == 0 {
                    retry = Duration::from_secs(15)
                }
            }
        });
        if let Some(old) = self.discovery_station_task.lock().replace(task) {
            old.abort();
        }
    }
}
