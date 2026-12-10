use super::*;
use twilight_db::{
    collection_search as local,
    logical_tracks::{Variant, build},
};

#[derive(Debug, Clone)]
pub struct CollectionSearchRequest {
    pub query: String,
    pub kind: local::Kind,
    pub scope: SongSearchScope,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionSource {
    pub id: String,
    pub name: String,
    pub kinds: Vec<local::Kind>,
}
#[derive(Debug, Clone)]
pub struct CollectionSearchPage {
    pub request: CollectionSearchRequest,
    pub items: Vec<Value>,
    pub total: usize,
    pub has_more: bool,
    pub warnings: Vec<String>,
    pub sources: Vec<CollectionSource>,
    pub local: Option<Arc<local::Page>>,
}
#[derive(Debug, Clone)]
pub struct CollectionDetail {
    pub item: Value,
    pub songs: Arc<SongSearchPage>,
    /// Provider cursor, not necessarily the number of tracks delivered.
    pub offset: usize,
    pub display_offset: usize,
    pub total: usize,
    pub total_known: bool,
    pub next_offset: Option<usize>,
    pub provider_tracks: Option<Arc<CollectionTrackCache>>,
}
#[derive(Debug, Clone)]
pub struct CollectionTrackCache {
    key: String,
    kind: local::Kind,
    plugin_id: String,
    context:String,
    data: CachedDetailData,
}
#[derive(Debug, Clone)]
enum CachedDetailData {
    Full(Vec<Value>),
    /// Provider cursor -> ordinal of the next displayed track.
    Cursors(BTreeMap<usize, usize>),
}
fn cancelled(cancel: &AtomicBool) -> CoreResult<()> {
    cancelled_for(cancel, crate::i18n::AppLocale::ZhCn)
}
fn cancelled_for(cancel: &AtomicBool, locale: crate::i18n::AppLocale) -> CoreResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(CoreError::Conflict(
            crate::i18n::pick(locale, "搜索已取消", "Search cancelled").into(),
        ))
    } else {
        Ok(())
    }
}
async fn cancellation(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}
fn supported(p: &TwilightMediaProviderRegistration, k: local::Kind) -> bool {
    p.health.as_ref().is_none_or(|h| h["available"] != false)
        && p.supported_methods.iter().any(|m| m == k.method())
        && (k != local::Kind::Albums
            || p.capabilities
                .contains(&TwilightMediaProviderCapability::Search))
}
#[allow(dead_code)]
fn tag(item: Value, kind: local::Kind, id: &str, name: &str, art: Option<&ArtworkBroker>) -> CoreResult<Value> {
    tag_for(item, kind, id, name, art, crate::i18n::AppLocale::ZhCn)
}
fn tag_for(
    item: Value,
    kind: local::Kind,
    id: &str,
    name: &str,
    art: Option<&ArtworkBroker>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    if !(item["id"].is_string() || item["id"].is_number()) || !item["name"].is_string() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "音源搜索返回的条目身份无效",
            "Provider search returned an item with an invalid identity",
        )));
    }
    let mut summary = json!({
        "kind": kind.as_str(), "providerId": id, "providerName": name,
        "id": item["id"], "name": item["name"]
    });
    for field in [
        "artist",
        "trackCount",
        "albumSize",
        "musicSize",
        "publishTime",
        "releaseType",
        "isExplicit",
        "playCount",
        "creatorName",
        "owned",
    ] {
        if let Some(value) = item.get(field) {
            summary[field] = value.clone();
        }
    }
    for field in ["cover", "picUrl"] {
        if let Some(value) = item.get(field) {
            summary[field] = value
                .as_str()
                .filter(|v| v.starts_with("cover://") || v.starts_with("twilight-media://image/"))
                .into();
        }
    }
    if let Some(art)=art && let Some(handle)=["coverSource","cover","coverUrl","picUrl"].iter().filter_map(|f|item[*f].as_str()).find_map(|s|art.grant(s)){
        summary["cover"]=handle.into();
    }
    Ok(summary)
}

impl TwilightRuntime {
    pub fn local_collection_view(
        &self,
        kind: local::Kind,
        id: &str,
        expected: Option<i64>,
        search: &str,
        sort: Option<(
            twilight_db::library::LibrarySort,
            twilight_db::library::SortDirection,
        )>,
    ) -> CoreResult<(
        Arc<local::Item>,
        twilight_db::library::CollectionMemberFacts,
        crate::library_view::LibraryView,
    )> {
        if kind == local::Kind::Playlists {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.app.resolved_locale(),
                "歌单使用歌单详情页",
                "Playlists use the playlist detail view",
            )));
        }
        let (revision, item) = self.collection_index.resolve(kind, id)?;
        if let Some(expected) = expected
            && expected != revision
        {
            return Err(twilight_db::DbError::StaleRevision {
                expected,
                actual: revision,
            }
            .into());
        }
        let db = self.app.db().clone();
        let window = twilight_db::library::collection_member_window(
            &db,
            &item.members,
            revision,
            search,
            sort,
        )?;
        Ok((
            item,
            window.facts.clone(),
            crate::library_view::LibraryView::from_members(db, window),
        ))
    }
    /// The complete local album membership; independent of the visible song filter or sort.
    pub fn local_album_members(&self, id: &str) -> CoreResult<(i64, Arc<local::Item>)> {
        Ok(self.collection_index.resolve_album_link(id)?)
    }

    pub fn local_album_view(
        &self,
        id: &str,
        expected: Option<i64>,
        search: &str,
        state: Option<&twilight_db::album_view::AlbumViewState>,
    ) -> CoreResult<(
        Arc<local::Item>,
        twilight_db::library::CollectionMemberFacts,
        crate::library_view::LibraryView,
        twilight_db::album_view::AlbumViewState,
    )> {
        let (revision, item) = self.local_album_members(id)?;
        if let Some(expected) = expected
            && expected != revision
        {
            return Err(twilight_db::DbError::StaleRevision {
                expected,
                actual: revision,
            }
            .into());
        }
        let db = self.app.db().clone();
        let state = match state {
            Some(state) => state.clone(),
            None => twilight_db::album_view::AlbumViewState::read(
                &db,
                item.summary["id"].as_str().ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        self.app.resolved_locale(),
                        "专辑身份无效",
                        "Invalid album identity",
                    ))
                })?,
            )?,
        };
        let window = twilight_db::library::album_member_window(
            &db,
            &item.members,
            revision,
            search,
            &state,
        )?;
        Ok((
            item,
            window.facts.clone(),
            crate::library_view::LibraryView::from_members(db, window),
            state,
        ))
    }
    pub async fn collection_sources(
        &self,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<(Vec<TwilightMediaProviderRegistration>, Vec<String>)> {
        let locale = self.app.resolved_locale();
        let mut tasks = tokio::task::JoinSet::new();
        for plugin in self.list_plugins().await.into_iter().filter(|p| {
            p.enabled
                && p.manifest
                    .plugin_type
                    .contains(&TwilightPluginType::Provider)
        }) {
            let manager = self.plugin_manager.clone();
            tasks.spawn(async move {
                let result = manager.ensure_plugin_active(&plugin.manifest.id).await;
                (plugin.manifest.name, result)
            });
        }
        let mut errors = Vec::new();
        while !tasks.is_empty() {
            tokio::select! {
                _=cancellation(&cancel)=>{tasks.detach_all();return Err(CoreError::Conflict(crate::i18n::pick(locale, "搜索已取消", "Search cancelled").into()));}
                result=tasks.join_next()=>{let (name,result)=result.unwrap().map_err(|e|CoreError::Conflict(e.to_string()))?;if let Err(error)=result{errors.push(format!("{name}：{error}"));}}
            }
        }
        Ok((
            self.plugin_manager
                .list_providers_in_registration_order()
                .await,
            errors,
        ))
    }
    async fn collection_provider_page(
        &self,
        p: TwilightMediaProviderRegistration,
        r: CollectionSearchRequest,
        limit: usize,
        offset: usize,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<(Vec<Value>, usize)> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let manager = self.plugin_manager.clone();
        let kind = r.kind;
        let name = p.name.clone();
        let provider = p.id.clone();
        let mut task = tokio::spawn(async move {
            manager
                .invoke_provider(
                    &p.plugin_id,
                    &p.id,
                    kind.method(),
                    &[json!(r.query.trim()), json!(limit), json!(offset)],
                    None,
                )
                .await
        });
        let value = tokio::select! {_=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "搜索已取消", "Search cancelled").into())),result=&mut task=>result.map_err(|e|CoreError::Conflict(e.to_string()))??};
        let rows = value["items"]
            .as_array()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "音源搜索返回格式无效",
                    "Provider search response format is invalid",
                ))
            })?;
        let total = value["total"]
            .as_u64()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "音源搜索缺少真实总量",
                    "Provider search response is missing total count",
                ))
            })?
            as usize;
        let items = rows
            .iter()
            .take(limit)
            .map(|v| tag_for(v.clone(), kind, &provider, &name, Some(&self.artwork), locale))
            .collect::<CoreResult<Vec<_>>>()?;
        Ok((items, total))
    }
    pub async fn search_collections(
        self: &Arc<Self>,
        r: CollectionSearchRequest,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<CollectionSearchPage> {
        let locale = self.app.resolved_locale();
        if !(1..=100).contains(&r.limit) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "搜索分页无效",
                "Invalid search pagination",
            )));
        }
        cancelled_for(&cancel, locale)?;
        let (providers, mut warnings) = if r.scope != SongSearchScope::Local {
            self.collection_sources(cancel.clone()).await?
        } else {
            (Vec::new(), Vec::new())
        };
        let mut sources = vec![
            CollectionSource {
                id: "all".into(),
                name: crate::i18n::pick(locale, "全部音源", "All Sources").into(),
                kinds: vec![
                    local::Kind::Albums,
                    local::Kind::Artists,
                    local::Kind::Playlists,
                ],
            },
            CollectionSource {
                id: "local".into(),
                name: crate::i18n::pick(locale, "本地音乐", "Local Music").into(),
                kinds: vec![
                    local::Kind::Albums,
                    local::Kind::Artists,
                    local::Kind::Playlists,
                ],
            },
        ];
        sources.extend(providers.iter().map(|p| {
            CollectionSource {
                id: p.id.clone(),
                name: p.name.clone(),
                kinds: [
                    local::Kind::Albums,
                    local::Kind::Artists,
                    local::Kind::Playlists,
                ]
                .into_iter()
                .filter(|k| supported(p, *k))
                .collect(),
            }
        }));
        let mut result = CollectionSearchPage {
            request: r.clone(),
            items: Vec::new(),
            total: 0,
            has_more: false,
            warnings: Vec::new(),
            sources,
            local: None,
        };
        if r.query.trim().is_empty() {
            return Ok(result);
        }
        if let SongSearchScope::Provider(id) = &r.scope {
            let provider = providers
                .iter()
                .find(|p| &p.id == id && supported(p, r.kind))
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "当前音源不支持此类搜索",
                            "Current audio source does not support this search type",
                        )
                        .into(),
                    )
                })?;
            (result.items, result.total) = self
                .collection_provider_page(
                    provider.clone(),
                    r.clone(),
                    r.limit,
                    r.offset,
                    cancel.clone(),
                )
                .await?;
        } else {
            let index = self.collection_index.clone();
            let request = r.clone();
            let flag = cancel.clone();
            let local = Arc::new(
                tokio::task::spawn_blocking(move || {
                    index.page(
                        request.kind,
                        &request.query,
                        // Local is always the first source, so its intersecting
                        // window is known before any provider reports a total.
                        request.offset,
                        request.limit,
                        Some(&flag),
                    )
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??,
            );
            result.items = local
                .items
                .iter()
                .map(|i| {
                    tag_for(
                        i.summary.clone(),
                        r.kind,
                        "local",
                        crate::i18n::pick(locale, "本地音乐", "Local Music"),
                        None,
                        locale,
                    )
                })
                .collect::<CoreResult<Vec<_>>>()?;
            result.total = local.total;
            if r.scope != SongSearchScope::Local {
                let selected = providers
                    .iter()
                    .filter(|p| supported(p, r.kind))
                    .cloned()
                    .collect::<Vec<_>>();
                let mut tasks = tokio::task::JoinSet::new();
                for (index, p) in selected.iter().cloned().enumerate() {
                    let rt = self.clone();
                    let req = r.clone();
                    let flag = cancel.clone();
                    tasks.spawn(async move {
                        (
                            index,
                            rt.collection_provider_page(p, req.clone(), req.limit, 0, flag)
                                .await,
                        )
                    });
                }
                let mut completed = BTreeMap::new();
                while let Some(item) = tasks.join_next().await {
                    let (index, page) = item.map_err(|e| CoreError::Conflict(e.to_string()))?;
                    completed.insert(index, page);
                }
                cancelled_for(&cancel, locale)?;
                let mut windows = Vec::new();
                for (index, page) in completed {
                    match page {
                        Ok((items, total)) => {
                            result.total = result
                                .total
                                .checked_add(total)
                                .ok_or_else(|| {
                                    CoreError::invalid_arg(crate::i18n::pick(
                                        locale,
                                        "音源搜索总量过大",
                                        "Provider search total is too large",
                                    ))
                                })?;
                            windows.push((selected[index].clone(), items, total));
                        }
                        Err(error) => warnings.push(format!("{}：{error}", selected[index].name)),
                    }
                }
                if !warnings.is_empty() && windows.is_empty() && result.total == 0 {
                    return Err(CoreError::Conflict(warnings.join("；")));
                }
                let mut skip = r.offset.saturating_sub(local.total);
                let mut remaining = r.limit - result.items.len();
                let mut requested = usize::from(!result.items.is_empty());
                let mut failed = 0;
                for (provider, first, total) in windows {
                    if remaining == 0 {
                        break;
                    }
                    if skip >= total {
                        skip -= total;
                        continue;
                    }
                    let start = skip;
                    skip = 0;
                    let count = remaining.min(total - start);
                    remaining -= count;
                    requested += 1;
                    if start.saturating_add(count) <= first.len() {
                        result
                            .items
                            .extend(first.into_iter().skip(start).take(count));
                    } else {
                        match self
                            .collection_provider_page(
                                provider.clone(),
                                r.clone(),
                                count,
                                start,
                                cancel.clone(),
                            )
                            .await
                        {
                            Ok((items, _)) => result.items.extend(items),
                            Err(error) => {
                                failed += 1;
                                warnings.push(format!("{}：{error}", provider.name));
                            }
                        }
                    }
                }
                if requested > 0 && failed == requested {
                    return Err(CoreError::Conflict(warnings.join("；")));
                }
            }
            local::confirm(self.app.db(), r.kind, local.revision)?;
            result.local = Some(local);
        }
        cancelled_for(&cancel, locale)?;
        if r.scope != SongSearchScope::Local {
            let current = self
                .plugin_manager
                .list_providers_in_registration_order()
                .await;
            let signature = |providers: &[TwilightMediaProviderRegistration]| {
                providers
                    .iter()
                    .filter(|p| supported(p, r.kind))
                    .map(|p| {
                        (
                            p.id.clone(),
                            p.plugin_id.clone(),
                            p.supported_methods.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            if signature(&current) != signature(&providers) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源在搜索期间发生变化，请重试",
                        "Audio sources changed during search; please retry",
                    )
                    .into(),
                ));
            }
        }
        result.has_more = result.total > r.offset.saturating_add(r.limit);
        result.warnings = warnings;
        Ok(result)
    }
    /// A search result page is only a display window. Play its full provider
    /// collection, using the displayed ordinal rather than guessing from a cursor.
    pub async fn play_provider_collection_row(self:&Arc<Self>,detail:Arc<CollectionDetail>,row:usize,key:&str,cancel:Arc<AtomicBool>)->CoreResult<PlaybackCoordinatorState>{
        let locale = self.app.resolved_locale();
        let selected=detail.songs.items.get(row).filter(|r|SongSearchPage::row_key(&r.track).is_ok_and(|k|k==key))
            .ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "所选曲目已变化", "Selected track changed").into()))?;
        let cache=detail.provider_tracks.as_ref().ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "音源详情不可用", "Provider detail is unavailable").into()))?;
        let provider=detail.item["providerId"].as_str().unwrap_or_default();
        let (p,context)=self.plugin_manager.browse_identity(provider).await?.filter(|(_,s)|s==&cache.context)
            .ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "浏览账号或音源已变化，请重新打开详情", "Browse account or audio source changed; please reopen details").into()))?;
        let source=super::provider_library::collection_source_for(&p,cache.kind.as_str(),&detail.item["id"],false,locale)?;
        let scope=self.open_browse_for(source,Some(&context),&cancel).await?.scope;
        let result=self.play_browse_recording(scope.clone(),detail.display_offset+row,selected.track["id"].as_str().unwrap_or_default().into(),json!({}),false,cancel).await;
        let _=self.close_provider_browse(&scope).await;result
    }
    pub async fn open_collection(
        self: &Arc<Self>,
        page: Arc<CollectionSearchPage>,
        key: &str,
        offset: usize,
        cached: Option<Arc<CollectionTrackCache>>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<CollectionDetail> {
        let locale = self.app.resolved_locale();
        let item = page
            .items
            .iter()
            .find(|v| collection_key(v) == key)
            .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "搜索结果已变化", "Search results changed").into()))?
            .clone();
        cancelled_for(&cancel, locale)?;
        let provider = item["providerId"].as_str().unwrap_or("local");
        let id = item["id"].clone();
        let limit = 30;
        let mut provider_tracks = None;
        let mut local_query_ids = None;
        let mut display_offset = offset;
        let mut local_records = HashMap::new();
        let tracks;
        let total;
        let mut total_known = true;
        let mut next_offset = None;
        let mut paged = false;
        let stamp = twilight_db::music_search::page(self.app.db(), "", 0, 1, Some(&cancel))?;
        if provider == "local" {
            let snapshot = page
                .local
                .clone()
                .ok_or_else(|| CoreError::Conflict(crate::i18n::pick(locale, "本地搜索快照已失效", "Local search snapshot expired").into()))?;
            let db = self.app.db().clone();
            let id = id
                .as_str()
                .ok_or_else(|| CoreError::invalid_arg(crate::i18n::pick(locale, "本地集合身份无效", "Invalid local collection identity")))?
                .to_owned();
            if page.request.kind == local::Kind::Playlists {
                local::confirm(&db, local::Kind::Playlists, snapshot.revision)?;
                let view =
                    twilight_db::playlist_view::open_playlist(&db, &id, &Default::default())?;
                total = view.entry_ids.len();
                let rows = twilight_db::playlist_view::read_playlist_rows(
                    &db,
                    &view,
                    offset..offset.saturating_add(limit).min(total),
                )?;
                let mut data = Vec::new();
                for (_, row) in rows {
                    if let Some(track) = row.track {
                        data.push(
                            db.read(|conn| twilight_db::music_search::track_data(conn, &track))?,
                        );
                        local_records.insert(track.id.clone(), track);
                    } else {
                        data.push(serde_json::from_str(
                            row.item
                                .snapshot_json
                                .as_deref()
                                .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "歌单来源尚未恢复", "Playlist source is not restored yet").into()))?,
                        )?);
                    }
                }
                local::confirm(&db, local::Kind::Playlists, snapshot.revision)?;
                tracks = data;
            } else {
                let collection = snapshot
                    .items
                    .iter()
                    .find(|i| i.summary["id"] == id)
                    .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "本地集合已不存在", "Local collection no longer exists").into()))?;
                total = collection.members.len();
                local_query_ids = Some(collection.members.clone());
                let records = tokio::task::spawn_blocking(move || {
                    local::tracks(&db, &snapshot, &id, offset, limit)
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
                tracks = records
                    .into_iter()
                    .map(|(record, value)| {
                        local_records.insert(record.id.clone(), record);
                        value
                    })
                    .collect::<Vec<_>>();
            }
        } else {
            let (p,context)=self.plugin_manager.browse_identity(provider).await?
                .filter(|(p,_)|p.health.as_ref().is_none_or(|h|h["available"]!=false))
                .ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable").into()))?;
            if cached.as_ref().is_some_and(|cache|cache.context!=context){return Err(CoreError::Conflict(crate::i18n::pick(locale, "浏览账号或音源已变化，请重新打开详情", "Browse account or audio source changed; please reopen details").into()));}
            paged = page.request.kind == local::Kind::Playlists
                && p.supported_methods
                    .iter()
                    .any(|m| m == "fetchPlaylistTracksPage");
            let method = match page.request.kind {
                local::Kind::Albums => "fetchAlbumTracks",
                local::Kind::Artists => "fetchArtistTopSongs",
                local::Kind::Playlists if paged => "fetchPlaylistTracksPage",
                local::Kind::Playlists => "fetchPlaylistTracks",
            };
            if !p.supported_methods.iter().any(|m| m == method) {
                return Err(CoreError::NotFound(crate::i18n::pick(locale, "当前音源不支持此详情", "Current audio source does not support this detail").into()));
            }
            let cached = cached.filter(|c| {
                c.key == key && c.kind == page.request.kind && c.plugin_id == p.plugin_id
            });
            match cached.as_deref().map(|c| &c.data) {
                Some(CachedDetailData::Full(all)) if !paged => {
                    total = all.len();
                    tracks = all.iter().skip(offset).take(limit).cloned().collect();
                    provider_tracks = cached;
                }
                _ => {
                    let mut positions = if let Some(CachedDetailData::Cursors(map)) =
                        cached.as_deref().map(|c| &c.data)
                    {
                        map.clone()
                    } else {
                        BTreeMap::from([(0, 0)])
                    };
                    if paged {
                        display_offset = *positions.get(&offset).ok_or_else(|| {
                            CoreError::Conflict(crate::i18n::pick(locale, "详情分页已变化，请重新打开", "Detail pagination changed; please reopen").into())
                        })?;
                    }
                    let args = if paged {
                        vec![id, json!(offset), json!(limit), json!(false)]
                    } else if page.request.kind == local::Kind::Playlists {
                        vec![id, json!(false)]
                    } else {
                        vec![id]
                    };
                    let manager = self.plugin_manager.clone();
                    let caller = p.clone();
                    let mut task = tokio::spawn(async move {
                        manager
                            .invoke_provider(&caller.plugin_id, &caller.id, method, &args, None)
                            .await
                    });
                    let value = tokio::select! {
                        _ = cancellation(&cancel) => return Err(CoreError::Conflict(crate::i18n::pick(locale, "读取详情已取消", "Reading details cancelled").into())),
                        r = &mut task => r.map_err(|e| CoreError::Conflict(e.to_string()))??
                    };
                    if !self
                        .plugin_manager
                        .list_providers_in_registration_order()
                        .await
                        .iter()
                        .any(|current| {
                            current.id == p.id
                                && current.plugin_id == p.plugin_id
                                && current
                                    .health
                                    .as_ref()
                                    .is_none_or(|h| h["available"] != false)
                                && current.supported_methods.iter().any(|m| m == method)
                        })
                    {
                        return Err(CoreError::Conflict(crate::i18n::pick(locale, "音源在读取详情期间发生变化", "Audio source changed while reading details").into()));
                    }
                    let rows = value
                        .as_array()
                        .or_else(|| value["tracks"].as_array())
                        .or_else(|| value["items"].as_array())
                        .ok_or_else(|| CoreError::invalid_arg(crate::i18n::pick(locale, "音源详情返回格式无效", "Provider detail response format is invalid")))?;
                    let data = if paged {
                        let delivered = display_offset.saturating_add(rows.len());
                        let more = value["hasMore"].as_bool().unwrap_or(rows.len() >= limit);
                        if more {
                            let cursor = match value.get("nextOffset").filter(|v| !v.is_null()) {
                                Some(v) => v.as_u64().ok_or_else(|| {
                                    CoreError::invalid_arg(crate::i18n::pick(locale, "音源返回的分页游标无效", "Provider returned an invalid pagination cursor"))
                                })? as usize,
                                None => offset.saturating_add(rows.len()),
                            };
                            if cursor <= offset {
                                return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "音源分页游标没有前进", "Provider pagination cursor did not advance")));
                            }
                            positions.insert(cursor, delivered);
                            next_offset = Some(cursor);
                        }
                        total_known = !more || value["total"].as_u64().is_some();
                        total = if more {
                            value["total"].as_u64().map_or(delivered, |n| n as usize)
                        } else {
                            delivered
                        };
                        tracks = rows.clone();
                        CachedDetailData::Cursors(positions)
                    } else {
                        total = rows.len();
                        tracks = rows.iter().skip(offset).take(limit).cloned().collect();
                        CachedDetailData::Full(rows.clone())
                    };
                    provider_tracks = Some(Arc::new(CollectionTrackCache {
                        key: key.into(),
                        kind: page.request.kind,
                        plugin_id: p.plugin_id.clone(),
                        context:context.clone(),
                        data,
                    }));
                }
            }
            if !self.plugin_manager.browse_identity(provider).await?.is_some_and(|(_,s)|s==context){return Err(CoreError::Conflict(crate::i18n::pick(locale, "浏览账号或音源已变化", "Browse account or audio source changed").into()))}
        }
        let items = tracks
            .into_iter()
            .map(|v| {
                Variant::new(
                    v,
                    if provider == "local" {
                        None
                    } else {
                        Some(provider)
                    },
                    if provider == "local" {
                        None
                    } else {
                        item["providerName"].as_str()
                    },
                    true,
                    1.,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let logical_items = build(items.clone(), &stamp.versions)?;
        twilight_db::music_search::confirm(
            self.app.db(),
            stamp.library_revision,
            &stamp.version_stamp,
        )?;
        cancelled_for(&cancel, locale)?;
        if !paged && total > offset.saturating_add(limit) {
            next_offset = Some(offset + limit);
        }
        let songs = Arc::new(SongSearchPage {
            items,
            logical_items,
            total,
            has_more: next_offset.is_some(),
            health: BTreeMap::new(),
            local_records,
            local_query_ids,
            library_revision: stamp.library_revision,
            version_stamp: stamp.version_stamp,
        });
        Ok(CollectionDetail {
            item,
            songs,
            offset,
            display_offset,
            total,
            total_known,
            next_offset,
            provider_tracks,
        })
    }
}
pub fn collection_key(item: &Value) -> String {
    json!([
        item["providerId"],
        item["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| item["id"].to_string())
    ])
    .to_string()
}
