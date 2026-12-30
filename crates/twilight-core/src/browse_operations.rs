//! Context commands capture the displayed occurrence and ranges, never a plugin cursor.
use super::*;
#[path="manual_queue.rs"] mod manual_queue;
use std::ops::Range;
use twilight_db::browse_actions::AggregateTarget;

#[derive(Clone, Debug)]
pub struct BrowseSelection {
    pub row: usize,
    pub track_id: String,
    pub ranges: Vec<Range<usize>>,
    pub order: Value,
}
#[derive(Clone, Debug)]
pub enum BrowseCommand {
    PlayNext,
    Copy,
    Favorite(bool),
    Aggregate {
        target: Option<String>,
        name: String,
    },
    ProviderPlaylist {
        id: Value,
    },
}
#[derive(Clone, Debug)]
pub enum BrowseReceipt {
    Notice(String),
    Copy(String),
}
#[derive(Clone, Debug, Default)]
pub struct BrowseMenuInfo {
    pub favorite: bool,
    pub has_ncm: bool,
    pub aggregates: Vec<(String, String)>,
}

struct Staged {
    file: std::fs::File,
    count: usize,
    all_favorite: bool,
    ncm: Vec<(Value, bool)>,
}
fn read_rows(file: std::fs::File) -> impl Iterator<Item = twilight_db::DbResult<Value>> {
    BufReader::new(file).lines().map(|l| {
        let line = l.map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))?;
        Ok(serde_json::from_str(&line)?)
    })
}
fn ncm_id(t: &Value) -> Option<Value> {
    t["ncmSongId"].as_u64().filter(|n| *n > 0).map(Value::from)
}
impl TwilightRuntime {
    pub async fn favorite_recent_selection(&self,scope:&ProviderBrowse,sel:&BrowseSelection,cancel:Arc<AtomicBool>)->CoreResult<(bool,usize)> {
        self.browse_anchor(scope,sel,&cancel).await?;
        let staged=self.browse_stage(scope,sel,false,&cancel).await?;
        self.browse_anchor(scope,sel,&cancel).await?;
        let db=self.app.db().clone();
        Ok(tokio::task::spawn_blocking(move||{
            let rows=read_rows(staged.file).collect::<twilight_db::DbResult<Vec<_>>>()?;
            twilight_db::browse_actions::toggle_app_favorites(&db,&rows,&cancel)
        }).await.map_err(|e|CoreError::Conflict(e.to_string()))??)
    }

    /// Append full ordered history ranges; only prime the first item if append starts playback.
    pub async fn append_recent_selection(&self,scope:&ProviderBrowse,sel:&BrowseSelection,cancel:Arc<AtomicBool>)->CoreResult<usize> {
        self.enqueue_browse_selection(scope,sel,false,cancel).await
    }
    pub async fn enqueue_browse_selection(&self,scope:&ProviderBrowse,sel:&BrowseSelection,next:bool,cancel:Arc<AtomicBool>)->CoreResult<usize> {
        let before=self.app.playback().snapshot();
        let empty=before.window.as_ref().and_then(|w|w.current.as_ref()).is_none();
        let rows=self.collect_browse_tracks(scope,sel,&cancel).await?;
        let mut sources=Sources::new(scope,self.app.settings().snapshot().ncm_playback_quality);
        let mut items=Vec::with_capacity(rows.len());
        for row in &rows {
            if cancel.load(Ordering::Acquire){return Err(CoreError::Conflict("歌曲选择已变化".into()));}
            let first=empty && items.is_empty();
            let (item,granted)=self.member_queue_item(scope,row,&mut sources,first).await?;
            if first && granted {
                let host=self.network_input_provider.provider_audio.get().ok_or_else(||CoreError::NotFound("音频服务未就绪".into()))?;
                tokio::select! {biased;_=cancellation(&cancel)=>return Err(CoreError::Conflict("歌曲选择已变化".into())),r=host.prime(&item)=>r?}
            }
            items.push(item);
        }
        self.browse_anchor(scope,sel,&cancel).await?;
        let count=items.len();let app=self.app.clone();
        tokio::task::spawn_blocking(move||{
            app.playback().insert_saved_member_items(&items,next,&before,&cancel)?;
            app.playback().save_playback_session(app.settings().snapshot().playback_resume_mode)
        }).await.map_err(|e|CoreError::Conflict(e.to_string()))??;
        Ok(count)
    }
    async fn browse_anchor(
        &self,
        scope: &ProviderBrowse,
        sel: &BrowseSelection,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let locale = self.app.resolved_locale();
        let w = self
            .provider_browse_window(scope, sel.row, 1, &sel.order, cancel)
            .await?;
        let t = w
            .items
            .into_iter()
            .next()
            .filter(|v| v["id"] == sel.track_id)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "选中的歌曲已变化，请重新选择",
                        "Selected track changed; please re-select",
                    )
                    .into(),
                )
            })?;
        let mut end = 0;
        for r in &sel.ranges {
            if r.start < end || r.start >= r.end || r.end > w.total {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "选区已变化", "Selection changed").into(),
                ));
            }
            end = r.end
        }
        if sel.ranges.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "没有选中的歌曲",
                "No tracks selected",
            )));
        }
        Ok(t)
    }
    async fn browse_stage(
        &self,
        scope: &ProviderBrowse,
        sel: &BrowseSelection,
        likes: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<Staged> {
        let locale = self.app.resolved_locale();
        let mut staged = BufWriter::new(tempfile::tempfile()?);
        let mut count = 0;
        let mut all = true;
        let mut ncm = Vec::new();
        let mut sources = Sources::new(scope, self.app.settings().snapshot().ncm_playback_quality);
        for range in &sel.ranges {
            let mut at = range.start;
            while at < range.end {
                let w = self
                    .provider_browse_window(
                        scope,
                        at,
                        (range.end - at).min(200),
                        &sel.order,
                        cancel,
                    )
                    .await?;
                if w.items.is_empty() {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "所选曲目不再属于当前列表",
                            "Selected tracks no longer belong to the current list",
                        )
                        .into(),
                    ));
                }
                let mut batch = Vec::new();
                for track in w.items {
                    let (item, _) = self
                        .member_queue_item(scope, &track, &mut sources, false)
                        .await?;
                    let mut v = if let Some(s) = &item.snapshot_json {
                        serde_json::from_str::<Value>(s)?
                    } else {
                        let t =
                            twilight_db::library::get_track_by_id(self.app.db(), &item.track_id)?
                                .ok_or_else(|| {
                                    CoreError::NotFound(
                                        crate::i18n::pick(
                                            locale,
                                            "本地歌曲已删除",
                                            "Local track was deleted",
                                        )
                                        .into(),
                                    )
                                })?;
                        let mut v = serde_json::to_value(&t)?;
                        v["filePath"] = t.portable_path.into();
                        v["cover"] = t.cover_ref.into();
                        v
                    };
                    if let Some(o) = v.as_object_mut() {
                        for k in ["audioUrl", "url", "headers", "referer"] {
                            o.remove(k);
                        }
                    }
                    if let Some(id) = ncm_id(&v) {
                        let liked = if likes {
                            self.ncm_read_like(&id, cancel).await?
                        } else {
                            false
                        };
                        if likes {
                            all &= liked
                        }
                        ncm.push((id, liked));
                    } else if likes {
                        batch.push(v.clone());
                    }
                    serde_json::to_writer(&mut staged, &v)?;
                    staged.write_all(b"\n")?;
                    count += 1;
                    at += 1;
                }
                if likes && !batch.is_empty() {
                    all &= twilight_db::music_search::favorite_states(self.app.db(), &batch)?
                        .iter()
                        .all(|v| *v);
                }
            }
        }
        staged.flush()?;
        let mut file = staged.into_inner().map_err(|e| e.into_error())?;
        file.seek(SeekFrom::Start(0))?;
        Ok(Staged {
            file,
            count,
            all_favorite: all && count > 0,
            ncm,
        })
    }
    async fn ncm_read_like(&self, id: &Value, cancel: &AtomicBool) -> CoreResult<bool> {
        let pm = &self.plugin_manager;
        let Some((p, _)) = pm.browse_identity("ncm").await? else {
            return Ok(false);
        };
        if !p.supported_methods.iter().any(|m| m == "isTrackLiked") {
            return Ok(false);
        }
        let ids = [id.clone()];
        tokio::select! {biased;_=cancellation(cancel)=>Err(CoreError::Conflict(crate::i18n::pick(self.app.resolved_locale(), "操作已取消", "Operation cancelled").into())),r=pm.invoke_provider(&p.plugin_id,"ncm","isTrackLiked",&ids,None)=>Ok(r?.as_bool().unwrap_or(false))}
    }
    pub async fn playlist_selection_snapshots(&self, scope:&ProviderBrowse, sel:&BrowseSelection, cancel:&AtomicBool) -> CoreResult<Vec<Value>> {
        self.browse_anchor(scope,sel,cancel).await?;
        let staged=self.browse_stage(scope,sel,false,cancel).await?;
        self.browse_anchor(scope,sel,cancel).await?;
        Ok(read_rows(staged.file).collect::<twilight_db::DbResult<Vec<Value>>>()?)
    }

    pub async fn browse_menu_info(
        &self,
        scope: &ProviderBrowse,
        sel: &BrowseSelection,
        cancel: &AtomicBool,
    ) -> CoreResult<BrowseMenuInfo> {
        self.browse_anchor(scope, sel, cancel).await?;
        let staged = self.browse_stage(scope, sel, true, cancel).await?;
        let lists = twilight_db::personal::list_playlists(self.app.db())?
            .into_iter()
            .filter(|p| p.kind == "aggregate" && p.external_source_path.is_none())
            .map(|p| (p.id, p.name))
            .collect();
        Ok(BrowseMenuInfo {
            favorite: staged.all_favorite,
            has_ncm: !staged.ncm.is_empty(),
            aggregates: lists,
        })
    }
    pub async fn run_browse_command(
        self: &Arc<Self>,
        scope: ProviderBrowse,
        sel: BrowseSelection,
        cmd: BrowseCommand,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<BrowseReceipt> {
        let locale = self.app.resolved_locale();
        let transport = self.app.playback().snapshot();
        let track = self.browse_anchor(&scope, &sel, &cancel).await?;
        if matches!(cmd, BrowseCommand::PlayNext) {
            let mut sources =
                Sources::new(&scope, self.app.settings().snapshot().ncm_playback_quality);
            let (item, _) = self
                .member_queue_item(&scope, &track, &mut sources, true)
                .await?;
            let app = self.app.clone();
            tokio::task::spawn_blocking(move || {
                app.playback().insert_browse_next(item, &transport, &cancel)
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??;
            let title = track["title"].as_str().unwrap_or("");
            return Ok(BrowseReceipt::Notice(match locale {
                crate::i18n::AppLocale::ZhCn => format!("下一首播放：{title}"),
                crate::i18n::AppLocale::EnUs => format!("Play next: {title}"),
            }));
        }
        let target = match &cmd {
            BrowseCommand::Aggregate { target, name } => Some(AggregateTarget::capture(
                self.app.db(),
                target.as_deref(),
                name,
            )?),
            _ => None,
        };
        let ncm = if matches!(
            cmd,
            BrowseCommand::Favorite(_) | BrowseCommand::ProviderPlaylist { .. }
        ) {
            self.plugin_manager.browse_identity("ncm").await?
        } else {
            None
        };
        let staged = self
            .browse_stage(
                &scope,
                &sel,
                matches!(cmd, BrowseCommand::Favorite(_)),
                &cancel,
            )
            .await?;
        self.browse_anchor(&scope, &sel, &cancel).await?;
        let count = staged.count;
        let db = self.app.db().clone();
        match cmd {
            BrowseCommand::Copy => {
                let mut out = String::new();
                for r in read_rows(staged.file) {
                    let r = r?;
                    let t = [
                        r["title"].as_str().unwrap_or("").trim(),
                        r["artist"].as_str().unwrap_or("").trim(),
                    ];
                    if !out.is_empty() {
                        out.push('\n')
                    }
                    out.push_str(
                        &t.into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" - "),
                    );
                }
                Ok(BrowseReceipt::Copy(out))
            }
            BrowseCommand::Aggregate { .. } => {
                let target = target.unwrap();
                let (_, added) = tokio::task::spawn_blocking(move || {
                    target.append(&db, read_rows(staged.file), &cancel)
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
                let skipped = count.saturating_sub(added);
                Ok(BrowseReceipt::Notice(if added == 0 {
                    crate::i18n::pick(
                        locale,
                        "所选歌曲已在歌单中",
                        "Selected tracks are already in the playlist",
                    )
                    .into()
                } else {
                    match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("已将 {added} 首歌曲加入歌单，跳过重复 {skipped} 首")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Added {added} track(s) to playlist; skipped {skipped} duplicate(s)")
                        }
                    }
                }))
            }
            BrowseCommand::Favorite(state) => {
                let mut succeeded = 0;
                if !staged.ncm.is_empty() {
                    let (p, stamp) = ncm.ok_or_else(|| {
                        CoreError::NotFound(
                            crate::i18n::pick(
                                locale,
                                "网易云音源不可用",
                                "NetEase audio source is unavailable",
                            )
                            .into(),
                        )
                    })?;
                    for (id, liked) in &staged.ncm {
                        if *liked == state {
                            continue;
                        }
                        if cancel.load(Ordering::Acquire)
                            || !self
                                .plugin_manager
                                .browse_identity("ncm")
                                .await?
                                .is_some_and(|(_, s)| s == stamp)
                        {
                            return Err(CoreError::Conflict(match locale {
                                crate::i18n::AppLocale::ZhCn => {
                                    format!("操作已中断，已更新 {succeeded} 首网易云歌曲")
                                }
                                crate::i18n::AppLocale::EnUs => {
                                    format!("Operation interrupted; updated {succeeded} NetEase track(s)")
                                }
                            }));
                        }
                        match self
                            .plugin_manager
                            .invoke_provider(
                                &p.plugin_id,
                                "ncm",
                                "likeTrack",
                                &[id.clone(), state.into()],
                                None,
                            )
                            .await
                        {
                            Ok(v) if v != false => succeeded += 1,
                            _ => {
                                return Err(CoreError::Conflict(match locale {
                                    crate::i18n::AppLocale::ZhCn => {
                                        format!("网易云未确认修改，已更新 {succeeded} 首")
                                    }
                                    crate::i18n::AppLocale::EnUs => {
                                        format!("NetEase did not confirm change; updated {succeeded} track(s)")
                                    }
                                }));
                            }
                        }
                    }
                }
                if count > staged.ncm.len() {
                    tokio::task::spawn_blocking(move || {
                        twilight_db::browse_actions::set_favorites(
                            &db,
                            read_rows(staged.file)
                                .filter(|r| r.as_ref().map_or(true, |v| ncm_id(v).is_none())),
                            state,
                            &cancel,
                        )
                    })
                    .await
                    .map_err(|e| CoreError::Conflict(e.to_string()))??;
                }
                Ok(BrowseReceipt::Notice(match (state, locale) {
                    (true, crate::i18n::AppLocale::ZhCn) => format!("已收藏 {count} 首歌曲"),
                    (true, crate::i18n::AppLocale::EnUs) => {
                        format!("Added {count} track(s) to Favorites")
                    }
                    (false, crate::i18n::AppLocale::ZhCn) => format!("已取消收藏 {count} 首歌曲"),
                    (false, crate::i18n::AppLocale::EnUs) => {
                        format!("Removed {count} track(s) from Favorites")
                    }
                }))
            }
            BrowseCommand::ProviderPlaylist { id } => {
                // The original button mutates the signed-in NetEase account, not an application playlist.
                if scope.provider != "ncm" || staged.ncm.is_empty() {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "所选曲目没有可写入网易云歌单的歌曲 ID",
                        "Selected tracks have no song IDs writable to a NetEase playlist",
                    )));
                }
                let (p, stamp) = ncm
                    .filter(|(_, s)| *s == scope.context)
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "登录账号已变化",
                                "Signed-in account changed",
                            )
                            .into(),
                        )
                    })?;
                let home = self
                    .provider_library(Some("ncm".into()), false, cancel.clone())
                    .await?;
                if !home.logged_in
                    || !home
                        .playlists
                        .iter()
                        .any(|v| v["id"] == id && v["owned"] == true)
                {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "目标歌单不可写，请重新选择",
                            "Target playlist is not writable; please re-select",
                        )
                        .into(),
                    ));
                }
                let mut added = 0;
                for part in staged.ncm.chunks(200) {
                    if cancel.load(Ordering::Acquire)
                        || !self
                            .plugin_manager
                            .browse_identity("ncm")
                            .await?
                            .is_some_and(|(_, s)| s == stamp)
                    {
                        return Err(CoreError::Conflict(match locale {
                            crate::i18n::AppLocale::ZhCn => {
                                format!("操作已中断，前 {added} 首已提交")
                            }
                            crate::i18n::AppLocale::EnUs => {
                                format!("Operation interrupted; first {added} track(s) submitted")
                            }
                        }));
                    }
                    let ids = part.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>();
                    match self
                        .plugin_manager
                        .invoke_provider(
                            &p.plugin_id,
                            "ncm",
                            "addTracksToPlaylist",
                            &[id.clone(), ids.into()],
                            None,
                        )
                        .await
                    {
                        Ok(v) if v != false => added += part.len(),
                        _ => {
                            return Err(CoreError::Conflict(match locale {
                                crate::i18n::AppLocale::ZhCn => {
                                    format!("音源未确认修改，前 {added} 首已提交")
                                }
                                crate::i18n::AppLocale::EnUs => {
                                    format!("Provider did not confirm change; first {added} track(s) submitted")
                                }
                            }));
                        }
                    }
                }
                Ok(BrowseReceipt::Notice(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("已将 {added} 首歌曲添加到歌单"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Added {added} track(s) to playlist")
                    }
                }))
            }
            BrowseCommand::PlayNext => unreachable!(),
        }
    }
}

impl TwilightRuntime {
    /// The view owns which recording represents each aggregate row. Resolve only the
    /// selected recording before committing, then let the native two-slot transport advance.
    pub async fn play_saved_playlist(
        self: &Arc<Self>,
        view: Arc<twilight_db::playlist_view::PlaylistSnapshot>,
        index: usize,
        mode: PlaybackOrderMode,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        if !view.has_provider_rows && view.aggregate.is_none() {
            let app = self.app.clone();
            return tokio::task::spawn_blocking(move || {
                app.playback().load_playlist(&view, index, mode)
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))?;
        }
        if index >= view.entry_ids.len()
            || view
                .aggregate
                .as_ref()
                .is_some_and(|a| a.rows[index].preference_unavailable)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "当前录音的首选音源不可用",
                    "Preferred provider for current recording is unavailable",
                )
                .into(),
            ));
        }
        let before = self.app.playback().snapshot();
        let mut sources = Sources {
            live:Default::default(),
            identities: Default::default(),
            network: None,
            quality: super::super::ncm_quality_str(
                self.app.settings().snapshot().ncm_playback_quality,
            ),
        };
        let mut file = BufWriter::new(tempfile::tempfile()?);
        let mut len = 0;
        let mut selected = None;
        for start in (0..view.entry_ids.len()).step_by(200) {
            if cancel.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "歌单播放已取消", "Playlist playback cancelled")
                        .into(),
                ));
            }
            for (i, row) in twilight_db::playlist_view::read_playlist_rows(
                self.app.db(),
                &view,
                start..start + 200,
            )? {
                if view
                    .aggregate
                    .as_ref()
                    .is_some_and(|a| a.rows[i].preference_unavailable)
                {
                    continue;
                }
                let (item, granted)=self.prepare_saved_row(&row,view.aggregate.is_some(),&mut sources).await?;
                if i == index {
                    if granted {
                        let host = self
                            .network_input_provider
                            .provider_audio
                            .get()
                            .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "音频服务未就绪", "Audio service is not ready").into()))?;
                        tokio::select! {biased;_=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "歌单播放已取消", "Playlist playback cancelled").into())),r=host.prime(&item)=>r?}
                    }
                    selected = Some(len)
                }
                serde_json::to_writer(&mut file, &item)?;
                file.write_all(b"\n")?;
                len += 1;
            }
        }
        let selected = selected.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "歌曲已不在歌单中",
                    "Track is no longer in the playlist",
                )
                .into(),
            )
        })?;
        let mut file = file.into_inner().map_err(|e| e.into_error())?;
        file.seek(SeekFrom::Start(0))?;
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            let mut lines = BufReader::new(file).lines();
            app.playback()
                .play_prepared_list(&before, &cancel, mode, |db| {
                    twilight_db::queue::create_prepared_playlist_queue(
                        db,
                        &view,
                        len,
                        selected,
                        if mode == PlaybackOrderMode::Shuffle {
                            QueueOrder::Shuffle
                        } else {
                            QueueOrder::Original
                        },
                        crate::playback::to_queue_play_mode(mode),
                        |_| {
                            if cancel.load(Ordering::Acquire) {
                                return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                                    locale,
                                    "歌单播放已取消",
                                    "Playlist playback cancelled",
                                )));
                            }
                            let line = lines
                                .next()
                                .transpose()
                                .map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))?
                                .ok_or_else(|| {
                                    twilight_db::DbError::invalid_arg(crate::i18n::pick(
                                        locale,
                                        "歌单快照不完整",
                                        "Playlist snapshot is incomplete",
                                    ))
                                })?;
                            Ok(serde_json::from_str(&line)?)
                        },
                    )
                })
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
}
