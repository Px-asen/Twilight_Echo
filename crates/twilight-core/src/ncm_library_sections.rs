//! Signed-in library sections. Recent is the local listening history filtered by
//! source; only an empty local ranking falls through to the provider's week.
use super::*;
#[path = "ncm_recent_view.rs"]
mod recent_view;
pub use recent_view::RecentViewOptions;
use std::{collections::HashSet, sync::atomic::Ordering};
use twilight_plugins::INTERNAL_NCM_PLUGIN_ID as PLUGIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NcmShelf {
    Albums,
    Artists,
    Follows,
    Followers,
    UserPlaylists,
    ArtistAlbums,
    ArtistPlaylists,
    ArtistIntro,
    ArtistFollowed,
    ArtistLookup,
    LinkedUserPlaylists,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NcmSongs {
    Recent(String),
    Liked(bool),
    Ranking,
    Album,
    Artist,
}

impl ProviderLibrary {
    async fn check_provider(
        &self,
        rt: &TwilightRuntime,
        cancel: &AtomicBool,
    ) -> CoreResult<Provider> {
        let locale = rt.app().resolved_locale();
        if cancel.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "已退出此页", "Exited this page").into(),
            ));
        }
        let p = self
            .active
            .as_ref()
            .filter(|_| self.logged_in)
            .cloned()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先登录音源账号",
                        "Please sign in to your provider account first",
                    )
                    .into(),
                )
            })?;
        if !rt
            .plugin_manager()
            .browse_identity(&p.id)
            .await?
            .is_some_and(|(cur, stamp)| cur.plugin_id == p.plugin_id && stamp == self.context)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "账号或音源已变化，请重新打开音乐库",
                    "Account or audio source changed; please reopen Library",
                )
                .into(),
            ));
        }
        Ok(p)
    }
    async fn check_ncm(&self, rt: &TwilightRuntime, cancel: &AtomicBool) -> CoreResult<Provider> {
        self.check_provider(rt, cancel).await
    }
    pub async fn ncm_read(
        &self,
        rt: &TwilightRuntime,
        section: NcmShelf,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let locale = rt.app().resolved_locale();
        let p = self.check_provider(rt, cancel).await?;
        let (method, args) = match section {
            NcmShelf::Albums => ("fetchSavedAlbums", vec![]),
            NcmShelf::Artists => ("fetchSavedArtists", vec![]),
            NcmShelf::Follows => (
                "fetchUserFollows",
                vec![self.profile["userId"].clone(), 100.into(), 0.into()],
            ),
            NcmShelf::Followers => (
                "fetchUserFolloweds",
                vec![self.profile["userId"].clone(), 100.into(), 0.into()],
            ),
            NcmShelf::UserPlaylists => ("fetchUserPlaylistsByUid", vec![entity["id"].clone()]),
            NcmShelf::ArtistLookup => (
                "searchArtists",
                vec![entity["name"].clone(), 8.into(), 0.into()],
            ),
            NcmShelf::LinkedUserPlaylists => (
                "fetchUserPlaylistsByUid",
                vec![entity["linkedUserId"].clone(), true.into()],
            ),
            NcmShelf::ArtistAlbums => ("fetchArtistAlbums", vec![entity["id"].clone()]),
            NcmShelf::ArtistPlaylists => ("fetchArtistPlaylists", vec![entity["id"].clone()]),
            NcmShelf::ArtistIntro => ("fetchArtistIntro", vec![entity["id"].clone()]),
            NcmShelf::ArtistFollowed => ("fetchArtistFollowState", vec![entity["id"].clone()]),
        };
        if !p.supported_methods.iter().any(|m| m == method) {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("音源不提供 {method}"),
                crate::i18n::AppLocale::EnUs => format!("Provider does not support {method}"),
            }));
        }
        let value = tokio::select! {biased;
            _=crate::hub::music_search::cancellation(cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "已退出此页", "Exited this page").into())),
            r=rt.plugin_manager().invoke_provider(&p.plugin_id,&p.id,method,&args,None)=>r?,
        };
        self.check_provider(rt, cancel).await?;
        Ok(value)
    }
    /// An acknowledged follow may write a durable provider receipt and change the
    /// browse stamp. Only refresh this same authenticated generation after it.
    pub async fn ncm_follow(
        &self,
        rt: &TwilightRuntime,
        artist: bool,
        id: &Value,
        next: bool,
        key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        let p = self.check_ncm(rt, &cancel).await?;
        let method = if artist { "followArtist" } else { "followUser" };
        if !p.supported_methods.iter().any(|m| m == method) {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("音源不提供 {method}"),
                crate::i18n::AppLocale::EnUs => format!("Provider does not support {method}"),
            }));
        }
        if p.id == "ncm" && p.plugin_id == PLUGIN {
            let account =
                crate::ncm_playlists::Account::capture(rt, &self.profile["userId"]).await?;
            let args = [id.clone(), json!(next), json!({"idempotencyKey":key})];
            let result = rt
                .plugin_manager()
                .invoke_provider(PLUGIN, "ncm", method, &args, Some(key))
                .await?;
            if result == false {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "网易云未确认关注状态",
                        "NetEase did not confirm follow state",
                    )
                    .into(),
                ));
            }
            let fresh = rt
                .provider_library(Some("ncm".into()), false, cancel.clone())
                .await?;
            if !fresh.logged_in
                || !account.matches_profile(&fresh.profile)
                || crate::ncm_playlists::Account::capture(rt, &fresh.profile["userId"]).await?
                    != account
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "账号已变化，请重新打开音乐库",
                        "Account changed; please reopen Library",
                    )
                    .into(),
                ));
            }
            return Ok(fresh);
        }
        let args = [id.clone(), json!(next)];
        let result = rt
            .plugin_manager()
            .invoke_provider(&p.plugin_id, &p.id, method, &args, Some(key))
            .await?;
        if result == false {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => format!("{}未确认关注状态", p.name),
                crate::i18n::AppLocale::EnUs => {
                    format!("{} did not confirm follow state", p.name)
                }
            }));
        }
        rt.provider_library(Some(p.id.clone()), false, cancel.clone())
            .await
    }
    pub async fn ncm_recent(
        &self,
        rt: &TwilightRuntime,
        source: &str,
        options: &RecentViewOptions,
        cancel: &AtomicBool,
    ) -> CoreResult<crate::ProviderBrowseWindow> {
        self.check_provider(rt,cancel).await?;
        Ok(rt.open_recent_history(source,options,cancel).await?.0)
    }
    pub async fn ncm_songs(
        &self,
        rt: &TwilightRuntime,
        kind: &NcmSongs,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<crate::ProviderBrowseWindow> {
        let p = self.check_provider(rt, cancel).await?;
        let src = match kind {
            NcmSongs::Album | NcmSongs::Artist => collection_source(
                &p,
                if *kind == NcmSongs::Album {
                    "albums"
                } else {
                    "artists"
                },
                &entity["id"],
                false,
            )?,
            NcmSongs::Recent(source) => {
                return Ok(rt.open_recent_history(source,&RecentViewOptions::history_defaults(),cancel).await?.0);
            }
            NcmSongs::Liked(force) => {
                if p.supported_methods
                    .iter()
                    .any(|m| m == "fetchLikedTracksPage")
                {
                    json!({
                        "providerId": p.id,
                        "method": "fetchLikedTracksPage",
                        "args": [0, 200, force],
                        "paging": {"offsetArg": 0, "limitArg": 1}
                    })
                } else {
                    collection_source(&p, "playlists", &entity["id"], *force)?
                }
            }
            NcmSongs::Ranking => {
                let rows = ranked_listening_rows(rt)?;
                if !rows.is_empty() {
                    return rt.seed_discovery(&p.id, &self.context, &rows, cancel).await;
                }
                if p.supported_methods.iter().any(|m| m == "fetchPlayRecords") {
                    json!({"providerId": p.id, "method": "fetchPlayRecords", "args": [1]})
                } else {
                    return rt
                        .seed_discovery(&p.id, &self.context, &Vec::new(), cancel)
                        .await;
                }
            }
        };
        rt.open_browse_for(src, Some(&self.context), cancel).await
    }
}

impl TwilightRuntime {
    pub async fn collect_browse_tracks(
        &self,
        scope: &crate::ProviderBrowse,
        selection: &crate::BrowseSelection,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        let locale = self.app().resolved_locale();
        let anchor = self
            .provider_browse_window(scope, selection.row, 1, &selection.order, cancel)
            .await?;
        if !anchor
            .items
            .first()
            .is_some_and(|t| t["id"] == selection.track_id)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "选中的歌曲已变化，请重新选择",
                    "Selected track changed; please re-select",
                )
                .into(),
            ));
        }
        let mut previous = 0;
        let mut out = Vec::new();
        for range in &selection.ranges {
            if range.start < previous || range.start >= range.end || range.end > anchor.total {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "选区已变化，请重新选择",
                        "Selection changed; please re-select",
                    )
                    .into(),
                ));
            }
            previous = range.end;
            let mut i = range.start;
            while i < range.end {
                if cancel.load(Ordering::Acquire) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "操作已取消", "Operation cancelled").into(),
                    ));
                }
                let limit = (range.end - i).min(200);
                let page = self
                    .provider_browse_window(scope, i, limit, &selection.order, cancel)
                    .await?;
                if page.items.is_empty() || page.items.len() > limit {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "音源分页未前进",
                            "Provider pagination did not advance",
                        )
                        .into(),
                    ));
                }
                i += page.items.len();
                out.extend(page.items);
            }
        }
        if out.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "未选择有效曲目",
                "No valid tracks selected",
            )));
        }
        Ok(out)
    }

    pub async fn browse_provider_like(
        &self,
        scope: &crate::ProviderBrowse,
        selection: &crate::BrowseSelection,
        like: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<String> {
        let locale = self.app().resolved_locale();
        let (p, stamp) = self
            .plugin_manager()
            .browse_identity(&scope.provider)
            .await?
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into(),
                )
            })?;
        if stamp != scope.context {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "账号或音源已变化，请重新打开页面",
                    "Account or audio source changed; please reopen the page",
                )
                .into(),
            ));
        }
        if !p.supported_methods.iter().any(|m| m == "likeTrack") {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前音源不支持在线喜欢操作",
                    "Current audio source does not support online favorite action",
                )
                .into(),
            ));
        }
        let rows = self.collect_browse_tracks(scope, selection, cancel).await?;
        let mut count = 0usize;
        for row in &rows {
            if cancel.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "操作已取消", "Operation cancelled").into(),
                ));
            }
            let tid = row["sourceTrackId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_owned()))
                .or_else(|| {
                    row["ncmSongId"]
                        .as_u64()
                        .map(|n| Value::Number(n.into()))
                })
                .unwrap_or_else(|| row["id"].clone());
            if tid.is_null() {
                continue;
            }
            let res = self
                .plugin_manager()
                .invoke_provider(
                    &p.plugin_id,
                    &p.id,
                    "likeTrack",
                    &[tid, Value::Bool(like)],
                    None,
                )
                .await?;
            if res == false {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源未确认喜欢状态",
                        "Provider did not confirm favorite state",
                    )
                    .into(),
                ));
            }
            count += 1;
        }
        if count == 0 {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "未找到可喜欢的歌曲 ID",
                "No likeable track ID found",
            )));
        }
        Ok(match locale {
            crate::i18n::AppLocale::ZhCn => {
                format!("{} {count} 首歌曲", if like { "已喜欢" } else { "已取消喜欢" })
            }
            crate::i18n::AppLocale::EnUs => format!(
                "{} {count} track(s)",
                if like { "Liked" } else { "Unliked" }
            ),
        })
    }

    pub async fn browse_provider_download(
        &self,
        scope: &crate::ProviderBrowse,
        selection: &crate::BrowseSelection,
        quality: crate::hub::provider_downloads::ProviderDownloadQuality,
        cancel: &AtomicBool,
    ) -> CoreResult<usize> {
        let rows = self.collect_browse_tracks(scope, selection, cancel).await?;
        let mut started = 0usize;
        for mut row in rows {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            let pid = row["providerId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| row["source"].as_str().filter(|s| !s.is_empty() && *s != "local"))
                .unwrap_or(&scope.provider)
                .to_owned();
            if row["providerId"].is_null() {
                row["providerId"] = Value::String(pid.clone());
            }
            self.downloads()
                .create(pid, row, quality, None)
                .await?;
            started += 1;
        }
        Ok(started)
    }

    pub async fn provider_playlist_action(
        &self,
        provider_id: &str,
        method: &str,
        args: Vec<Value>,
    ) -> CoreResult<Value> {
        let locale = self.app().resolved_locale();
        let (p, _) = self
            .plugin_manager()
            .browse_identity(provider_id)
            .await?
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into(),
                )
            })?;
        if !p.supported_methods.iter().any(|m| m == method) {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("当前音源不支持 {method}"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Current audio source does not support {method}")
                }
            }));
        }
        let key = uuid::Uuid::new_v4().to_string();
        let res = self
            .plugin_manager()
            .invoke_provider(&p.plugin_id, &p.id, method, &args, Some(&key))
            .await?;
        if res == false {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "音源未确认歌单修改",
                    "Provider did not confirm playlist change",
                )
                .into(),
            ));
        }
        Ok(res)
    }
}
fn ranked_listening_rows(rt:&TwilightRuntime)->CoreResult<Vec<Value>> {
    let sql="SELECT track_snapshot_json,stat_key,source_ids_json,last_played_at FROM listening_track_stats WHERE plays>0 OR seconds>0 ORDER BY plays DESC,seconds DESC,last_played_at DESC,stat_key LIMIT 100";
    let db = rt.app().db();
    let stats = db.read(|c| {
        let mut st = c.prepare(sql)?;
        Ok(st
            .query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?)
    })?;
    let mut rows = Vec::new();
    for (snapshot, key, sources, at) in stats {
        let refs: Value = serde_json::from_str(&sources)?;
        let dto = snapshot
            .as_deref()
            .map(serde_json::from_str::<Value>)
            .transpose()?;
        let dto = match dto {
            Some(v) if v["id"].is_string() => v,
            _ => {
                let id = refs[0]["trackId"].as_str().unwrap_or(&key);
                let Some(t) = twilight_db::library::get_track_by_id(db, id)? else {
                    continue;
                };
                json!({"id":t.id,"title":t.title,"artist":t.artist,"album":t.album,"duration":t.duration,"source":t.source,"sampleRate":t.sample_rate,"bitDepth":t.bits_per_sample,"codec":t.codec,"trackNumber":t.track_number,"filePath":t.portable_path,"addedAt":t.added_at,"ncmSongId":t.source_track_id.as_ref().and_then(|s|s.parse::<u64>().ok())})
            }
        };
        rows.push((at, dto));
    }
    let mut seen = HashSet::new();
    Ok(rows
        .into_iter()
        .filter_map(|(at, mut v)| {
            v["lastPlayed"] = at.into();
            let id = v["id"].as_str()?;
            seen.insert(id.to_owned()).then_some(v)
        })
        .collect())
}
