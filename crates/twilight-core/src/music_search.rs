//! Unified song pages. Slow plugin RPCs never own the playback transport lane.
use super::*;
use twilight_db::{
    logical_tracks::{self, LogicalTrack, Variant, Versions},
    music_search as local,
    search_relevance::{Fields, Query, Signals, normalize, score},
    search_spelling::Index,
};

/// Only packages whose playback contract has been migrated to the native grant reader.
/// Other extensions keep their existing locator contract (including local libraries).
fn uses_native_search_reader(plugin: &str, source: &str) -> bool {
    matches!((plugin, source),
        ("com.twilightecho.provider.ncm","ncm") |
        ("com.twilightecho.provider.bilibili","bili") |
        ("com.twilightecho.provider.qqmusic","qq") |
        ("com.twilightecho.provider.kugou","kugou") |
        ("com.twilightecho.provider.ytmusic","ytm") |
        ("com.twilightecho.provider.qishui","qishui") |
        ("com.twilightecho.provider.jellyfin","jellyfin") |
        ("com.twilightecho.provider.navidrome","navidrome"))
}
pub(super) enum PreparedTrackSource {
    /// The host has already verified the grant and opened the first reader.
    Recording(QueueInsertItem),
    Locator { item: QueueInsertItem, url: Option<String>, expires: Option<i64> },
}
#[derive(Debug, Clone)]
pub struct SongSearchRequest {
    pub query: String,
    pub limit: usize,
    pub offset: usize,
    pub local_only: bool,
}
impl SongSearchRequest {
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            limit: 20,
            offset: 0,
            local_only: false,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongSearchScope {
    All,
    Local,
    Provider(String),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchProviderHealth {
    pub provider_id: String,
    pub provider_name: String,
    pub available: bool,
    pub searchable: bool,
    pub result_count: usize,
    pub last_error: Option<String>,
    pub plugin_status: Option<String>,
    pub success_rate: Option<f64>,
    pub playback_url_success_rate: Option<f64>,
    pub playback_url_last_error: Option<String>,
    pub last_checked_at: Option<String>,
}
#[derive(Debug, Clone)]
pub struct SongSearchPage {
    pub items: Vec<Variant>,
    pub logical_items: Vec<LogicalTrack>,
    pub health: BTreeMap<String, SearchProviderHealth>,
    pub total: usize,
    pub has_more: bool,
    pub library_revision: i64,
    pub version_stamp: local::VersionStamp,
    pub local_records: HashMap<String, TrackRecord>,
    pub local_query_ids: Option<Vec<String>>,
}
impl SongSearchPage {
    /// A playable row is a specific track record, not just a file or provider identity.
    /// Different database tracks may intentionally point at the same source file.
    pub fn row_key(track: &Value) -> twilight_db::DbResult<String> {
        Ok(json!([
            "search-row",
            twilight_db::playlist_migration::source_key(track)?,
            track["id"]
        ])
        .to_string())
    }

    pub fn row(&self, key: &str) -> Option<&Variant> {
        self.items
            .iter()
            .find(|v| Self::row_key(&v.track).is_ok_and(|k| k == key))
    }

    pub fn row_or_source(&self, key: &str) -> Option<&Variant> {
        self.row(key).or_else(|| {
            self.items.iter().find(|v| {
                twilight_db::playlist_migration::source_key(&v.track).is_ok_and(|k| k == key)
            })
        })
    }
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
pub(super) async fn cancellation(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}
fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").into()
}

fn network_track(name: &str, entry: &NetworkEntry) -> Value {
    let meta = entry.metadata.as_ref();
    let title = entry
        .name
        .rsplit_once('.')
        .map_or(entry.name.as_str(), |(base, _)| base);
    let mut track = json!({"id":entry.id,"title":meta.and_then(|m|m.title.as_deref()).unwrap_or(title),"artist":meta.and_then(|m|m.artist.as_deref()).unwrap_or(name),"album":meta.and_then(|m|m.album.as_deref()).unwrap_or(name),"filePath":"","fileName":entry.name,"duration":meta.and_then(|m|m.duration_secs).unwrap_or(0.),"size":entry.size_bytes.unwrap_or(0),"cover":null,"lyrics":null,"source":"network","networkSource":{"profileId":entry.profile_id,"entry":entry}});
    if let Some(format) = meta.and_then(|m| m.format.as_ref()) {
        track["format"] = format.clone().into();
    }
    track
}
fn network_page(
    profiles: &[twilight_network::NetworkSourceProfileSummary],
    libraries: &BTreeMap<String, twilight_network::store::NetworkProfileLibrary>,
    request: &SongSearchRequest,
) -> CoreResult<(Vec<Variant>, usize)> {
    network_page_for(profiles, libraries, request, crate::i18n::AppLocale::ZhCn)
}
fn network_page_for(
    profiles: &[twilight_network::NetworkSourceProfileSummary],
    libraries: &BTreeMap<String, twilight_network::store::NetworkProfileLibrary>,
    request: &SongSearchRequest,
    locale: crate::i18n::AppLocale,
) -> CoreResult<(Vec<Variant>, usize)> {
    let raw = request.query.trim().to_lowercase();
    let mut entries = Vec::new();
    for profile in profiles {
        if let Some(library) = libraries.get(&profile.id) {
            for entry in &library.entries {
                if raw.is_empty() || entry.name.to_lowercase().contains(&raw) {
                    entries.push((profile.name.as_str(), entry));
                }
            }
        }
    }
    let mut query = Query::new(&request.query);
    let matches = |query: &Query| {
        entries
            .iter()
            .filter(|(name, entry)| {
                if query.is_multi_token {
                    Fields::from_track(&network_track(name, entry)).matches(query, true)
                } else {
                    let m = entry.metadata.as_ref();
                    [
                        m.and_then(|m| m.title.as_deref()),
                        m.and_then(|m| m.artist.as_deref()),
                        m.and_then(|m| m.album.as_deref()),
                        Some(entry.name.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|v| normalize(v).contains(&query.full_normalized))
                }
            })
            .collect::<Vec<_>>()
    };
    if query.full_normalized.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let mut found = matches(&query);
    if found.is_empty() {
        let mut index = Index::default();
        for (name, entry) in &entries {
            let track = network_track(name, entry);
            index.add_track(
                track["title"].as_str().unwrap(),
                track["artist"].as_str().unwrap(),
                track["album"].as_str().unwrap(),
            );
        }
        if let Some(correction) = index.suggest(&request.query) {
            query = Query::new(&correction.corrected_query);
            query.typo_penalty_factor = correction.penalty_factor;
            found = matches(&query);
        }
    }
    let total = found.len();
    let mut out = Vec::new();
    for (name, entry) in found.into_iter().skip(request.offset).take(request.limit) {
        out.push(Variant::new(
            network_track(name, entry),
            None,
            Some(crate::i18n::pick(locale, "网络源", "Network")),
            true,
            1.,
        )?);
    }
    Ok((out, total))
}
fn compare_items(left: &Variant, right: &Variant, versions: &Versions) -> std::cmp::Ordering {
    logical_tracks::priority(left, right, versions)
        .expect("validated source identities")
        .then_with(|| {
            logical_tracks::title_order(
                &string(&left.track, "title"),
                &string(&right.track, "title"),
            )
        })
        .then_with(|| {
            logical_tracks::title_order(
                &string(&left.track, "artist"),
                &string(&right.track, "artist"),
            )
        })
        .then_with(|| {
            logical_tracks::id_order(&string(&left.track, "id"), &string(&right.track, "id"))
        })
}
/// Full source ordering after per-source pages have been collected.
pub fn merge_results(
    mut items: Vec<Variant>,
    versions: &Versions,
    query: &str,
) -> CoreResult<(Vec<Variant>, Vec<LogicalTrack>)> {
    items.sort_by(|a, b| compare_items(a, b, versions));
    let mut logical = logical_tracks::build(items.clone(), versions)?;
    let query = Query::new(query);
    let mut ranks = HashMap::new();
    let mut logical_ranks = HashMap::new();
    for group in &logical {
        let mut preferred = false;
        let mut best = f64::NEG_INFINITY;
        for variant in &group.variants {
            preferred |= versions.preferred(&variant.track)?;
            best = best.max(
                score(
                    &Fields::from_track(&variant.track),
                    &query,
                    true,
                    &Signals::from_track(&variant.track),
                )
                .total,
            );
        }
        if !best.is_finite() {
            best = 0.;
        }
        logical_ranks.insert(group.id.clone(), (preferred, best));
        for variant in &group.variants {
            ranks.insert(serde_json::to_string(&variant.track)?, (preferred, best));
        }
    }
    let compare_rank = |a: (bool, f64), b: (bool, f64)| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1));
    logical.sort_by(|a, b| {
        compare_rank(logical_ranks[&a.id], logical_ranks[&b.id])
            .then_with(|| compare_items(&a.variants[0], &b.variants[0], versions))
    });
    items.sort_by(|a, b| {
        compare_rank(
            ranks[&serde_json::to_string(&a.track).unwrap()],
            ranks[&serde_json::to_string(&b.track).unwrap()],
        )
        .then_with(|| compare_items(a, b, versions))
    });
    Ok((items, logical))
}

impl TwilightRuntime {
    pub async fn play_search_result(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        cancelled(&cancel)?;
        let locale = self.app.resolved_locale();
        let group = page
            .logical_items
            .iter()
            .find(|g| {
                twilight_db::playlist_migration::source_key(&g.preferred_track)
                    .is_ok_and(|key| key == source_key)
            })
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "搜索结果已不存在", "Search result no longer exists")
                        .into(),
                )
            })?;
        if group.preference_unavailable {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "偏好来源未载入，请在版本管理中选择来源",
                    "Preferred source is not loaded; please select a source in version manager",
                )
                .into(),
            ));
        }
        let row_key = SongSearchPage::row_key(&group.preferred_track)?;
        self.play_search_track(page, &row_key, cancel).await
    }

    /// Explicit track activation also supports a nonpreferred variant selected by the user.
    pub async fn play_search_track(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.execute_search_track(page, source_key, cancel, false)
            .await
    }

    /// Search-page activation preserves the whole authoritative local query, including rows
    /// outside the rendered page. For non-local/unified searches, queues all available items
    /// on the page starting at the clicked index using lazy provider URL resolution.
    pub async fn play_search_page_track(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let Some(ids) = &page.local_query_ids else {
            cancelled_for(&cancel, locale)?;
            let clicked = page
                .row_or_source(source_key)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "搜索结果已变化", "Search results changed")
                            .into(),
                    )
                })?;
            if !clicked.provider_available {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable")
                        .into(),
                ));
            }
            let clicked_row_key = SongSearchPage::row_key(&clicked.track)?;
            let candidates: Vec<&Variant> = if !page.logical_items.is_empty() {
                let mut out = Vec::new();
                for group in &page.logical_items {
                    if group.preference_unavailable {
                        out.extend(group.variants.iter());
                    } else if let Some(pref) = group
                        .variants
                        .iter()
                        .find(|v| v.track["id"] == group.preferred_track["id"])
                    {
                        out.push(pref);
                    } else if let Some(first) = group.variants.first() {
                        out.push(first);
                    }
                }
                if out.iter().any(|v| {
                    SongSearchPage::row_key(&v.track).is_ok_and(|k| k == clicked_row_key)
                }) {
                    out
                } else {
                    page.items.iter().collect()
                }
            } else {
                page.items.iter().collect()
            };
            let available: Vec<&Variant> = candidates
                .into_iter()
                .filter(|v| v.provider_available)
                .collect();
            if available.len() <= 1 {
                return self.play_search_track(page, source_key, cancel).await;
            }
            let selected = available
                .iter()
                .position(|v| SongSearchPage::row_key(&v.track).is_ok_and(|k| k == clicked_row_key))
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "搜索结果已变化", "Search results changed")
                            .into(),
                    )
                })?;
            return self.play_prepared_search_rows(&page, available, selected, PlaybackOrderMode::Sequential, cancel).await;
        };
        cancelled_for(&cancel, locale)?;
        let entry = page
            .row_or_source(source_key)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "搜索结果已变化", "Search results changed").into(),
                )
            })?;
        let id = string(&entry.track, "id");
        let record = page
            .local_records
            .get(&id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "本地歌曲已不存在", "Local track no longer exists")
                        .into(),
                )
            })?
            .clone();
        let selected = ids
            .iter()
            .position(|k| *k == id)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "歌曲不属于当前查询",
                        "Track does not belong to current query",
                    )
                    .into(),
                )
            })?;
        let expected = self.app.playback().snapshot();
        let app = self.app.clone();
        let state = tokio::task::spawn_blocking(move || {
            let items = page
                .local_query_ids
                .as_ref()
                .unwrap()
                .iter()
                .map(|track_id| QueueInsertItem {
                    track_id: track_id.clone(),
                    snapshot_json: None,
                })
                .collect::<Vec<_>>();
            app.playback()
                .play_local_search_query(&expected, &page, &items, selected, &record, &cancel)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.plugin_manager.set_active_playback_url(None).await;
        Ok(state)
    }

    /// The local library's online toggle presents raw source variants, sorted/filtered
    /// by the current library view. Do not substitute the preferred version of a recording.
    pub async fn play_visible_search_rows(
        &self,
        page: Arc<SongSearchPage>,
        keys: Vec<String>,
        selected_key: String,
        mode: PlaybackOrderMode,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let mut rows = Vec::with_capacity(keys.len());
        let mut selected = None;
        for key in &keys {
            let row = page
                .row(key)
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(locale, "搜索结果已变化", "Search results changed").into(),
                    )
                })?;
            if key == &selected_key {
                if !row.provider_available {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable")
                            .into(),
                    ));
                }
                selected = Some(rows.len());
            }
            if row.provider_available {
                rows.push(row);
            }
        }
        let selected = selected.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "选中曲目不在当前结果中",
                    "Selected track is not in current results",
                )
                .into(),
            )
        })?;
        self.play_prepared_search_rows(&page, rows, selected, mode, cancel)
            .await
    }

    async fn play_prepared_search_rows(
        &self,
        page: &SongSearchPage,
        available: Vec<&Variant>,
        selected: usize,
        mode: PlaybackOrderMode,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let expected = self.app.playback().snapshot();
        let mut items = Vec::with_capacity(available.len());
        let mut local_records = Vec::new();
        let mut active_url = None;
        for (pos, v) in available.iter().enumerate() {
            cancelled(&cancel)?;
            if v.local {
                let id = string(&v.track, "id");
                if let Some(rec) = page.local_records.get(&id) {
                    local_records.push(rec.clone());
                }
                items.push(QueueInsertItem {
                    track_id: id,
                    snapshot_json: None,
                });
            } else if pos == selected {
                let (item, url) = self
                    .prepare_track_source(&v.source, false, v.track.clone(), &cancel)
                    .await?;
                active_url = url;
                items.push(item);
            } else {
                items.push(
                    self.prepare_lazy_queue_item(&v.source, false, v.track.clone())
                        .await?,
                );
            }
        }

        let app = self.app.clone();
        let state = tokio::task::spawn_blocking(move || {
            app.playback()
                .play_prepared_list(&expected, &cancel, mode, move |db| {
                    twilight_db::queue::create_library_queue_fenced(
                        db,
                        None,
                        &items,
                        if mode == PlaybackOrderMode::Shuffle {
                            twilight_db::queue::QueueOrder::Shuffle
                        } else {
                            twilight_db::queue::QueueOrder::Original
                        },
                        Some(crate::playback::to_queue_play_mode(mode)),
                        Some(selected),
                        "search",
                        None,
                        &local_records,
                    )
                })
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.plugin_manager
            .set_active_playback_url(active_url)
            .await;
        Ok(state)
    }

    pub async fn enqueue_search_track(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.execute_search_track(page, source_key, cancel, true)
            .await
    }

    pub async fn play_tag_collection(
        &self,
        expected: PlaybackCoordinatorState,
        id: String,
        token: twilight_db::music_tags::Token,
        start: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let app = self.app.clone();
        let tag_id = id.clone();
        let guard = cancel.clone();
        let (plan, index) = tokio::task::spawn_blocking(move || {
            twilight_db::music_tags::playback_plan(
                app.db(),
                &tag_id,
                &token,
                start.as_deref(),
                &guard,
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.play_ordered_sources(expected, plan, index, cancel, move |db, items, cancel| {
            twilight_db::music_tags::create_queue(db, &id, &token, items, index, cancel)
        })
        .await
    }
    pub async fn play_version_source(
        &self,
        expected: PlaybackCoordinatorState,
        catalog: Arc<twilight_db::version_catalog::Catalog>,
        key: String,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let app = self.app.clone();
        let c = catalog.clone();
        let start = key.clone();
        let guard = cancel.clone();
        let plan = tokio::task::spawn_blocking(move || c.playback_plan(app.db(), &start, &guard))
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.play_ordered_sources(expected, plan, 0, cancel, move |db, items, cancel| {
            catalog.create_queue(db, &key, items, cancel)
        })
        .await
    }
    pub(super) async fn play_ordered_sources(
        &self,
        expected: PlaybackCoordinatorState,
        plan: Vec<(String, Value)>,
        index: usize,
        cancel: Arc<AtomicBool>,
        create: impl FnOnce(
            &twilight_db::TwilightDb,
            &[QueueInsertItem],
            &AtomicBool,
        ) -> twilight_db::DbResult<twilight_db::queue::LibraryQueueSnapshot>
        + Send
        + 'static,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        if index >= plan.len() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "没有可播放的来源", "No playable source found").into(),
            ));
        }
        let mut items = Vec::with_capacity(plan.len());
        let mut active_url = None;
        for (pos, (provider, track)) in plan.into_iter().enumerate() {
            cancelled_for(&cancel, locale)?;
            if pos == index {
                let (item, url) = tokio::select! {
                    r=Box::pin(self.prepare_track_source(&provider,provider=="local",track,&cancel))=>r?,
                    _=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "已取消准备播放集合", "Cancelled preparing playback collection").into())),
                };
                active_url = url;
                items.push(item);
            } else {
                let item = tokio::select! {
                    r=Box::pin(self.prepare_lazy_queue_item(&provider,provider=="local",track))=>r?,
                    _=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "已取消准备播放集合", "Cancelled preparing playback collection").into())),
                };
                items.push(item);
            }
        }
        let app = self.app.clone();
        let result = tokio::task::spawn_blocking(move || {
            app.playback()
                .play_prepared_collection(&expected, &cancel, |db| create(db, &items, &cancel))
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.plugin_manager
            .set_active_playback_url(active_url)
            .await;
        Ok(result)
    }
    /// Resolves a host-owned local or provider snapshot into a lazy native queue entry.
    pub async fn prepare_lazy_queue_item(
        &self,
        provider_id: &str,
        local: bool,
        mut track: Value,
    ) -> CoreResult<QueueInsertItem> {
        let locale = self.app.resolved_locale();
        if provider_id == "network" {
            let entry: NetworkEntry =
                serde_json::from_value(track["networkSource"]["entry"].clone())?;
            let profiles = self.network_sources.list_profiles().await?;
            let libraries = self.network_library_store.load_all().await?;
            if !profiles.iter().any(|p| p.id == entry.profile_id)
                || !libraries
                    .get(&entry.profile_id)
                    .is_some_and(|library| library.entries.contains(&entry))
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "网络资源已变化，请重新搜索",
                        "Network resource changed; please search again",
                    )
                    .into(),
                ));
            }
            self.cache_network_entries(std::slice::from_ref(&entry));
            track["streamUrl"] =
                build_network_entry_uri(&entry.profile_id, &entry.id, false).into();
            track["playlistSourceSnapshot"] = true.into();
            return Ok(QueueInsertItem {
                track_id: string(&track, "id"),
                snapshot_json: Some(track.to_string()),
            });
        }
        if local {
            return Ok(QueueInsertItem {
                track_id: string(&track, "id"),
                snapshot_json: None,
            });
        }
        let providers = self.plugin_manager.list_registered_providers().await;
        let provider = providers
            .iter()
            .find(|p| {
                p.id == provider_id && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable")
                        .into(),
                )
            })?;
        if !self
            .list_plugins()
            .await
            .iter()
            .any(|p| p.manifest.id == provider.plugin_id && p.enabled)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "音源插件已停用", "Provider plugin is disabled").into(),
            ));
        }
        let quality = ncm_quality_str(self.app.settings().snapshot().ncm_playback_quality);
        provider_audio::queue_item_for(&track, &provider.id, &provider.plugin_id, quality, locale)
    }

    pub async fn play_next_search_track(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let variant = page
            .row_or_source(source_key)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "搜索音源已不存在", "Search source no longer exists")
                        .into(),
                )
            })?;
        if !variant.provider_available {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable")
                    .into(),
            ));
        }
        let expected = self.app.playback().snapshot();
        let item = self
            .prepare_lazy_queue_item(&variant.source, variant.local, variant.track.clone())
            .await?;
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            app.playback().insert_browse_next(item, &expected, &cancel)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }

    pub async fn like_search_provider_tracks(
        &self,
        page: Arc<SongSearchPage>,
        keys: &[String],
        like: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<usize> {
        let locale = self.app.resolved_locale();
        let providers = self.plugin_manager.list_registered_providers().await;
        let mut updated = 0usize;
        for key in keys {
            cancelled_for(&cancel, locale)?;
            let variant = page
                .row_or_source(key)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "搜索结果已变化，请重新搜索",
                            "Search results changed; please search again",
                        )
                        .into(),
                    )
                })?;
            let provider_id = if !variant.track["ncmSongId"].is_null() {
                "ncm".to_string()
            } else {
                variant.source.clone()
            };
            let reg = providers
                .iter()
                .find(|p| {
                    p.id == provider_id && p.supported_methods.iter().any(|m| m == "likeTrack")
                })
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "当前音源不支持账号喜欢操作",
                            "Current audio source does not support account favorites",
                        )
                        .into(),
                    )
                })?;
            let song_id = if !variant.track["ncmSongId"].is_null() {
                variant.track["ncmSongId"].clone()
            } else {
                variant.track["id"].clone()
            };
            let res = self
                .plugin_manager
                .invoke_provider(
                    &reg.plugin_id,
                    &reg.id,
                    "likeTrack",
                    &[song_id, Value::Bool(like)],
                    None,
                )
                .await?;
            if res == Value::Bool(false) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源未确认喜欢状态",
                        "Provider did not confirm favorite state",
                    )
                    .into(),
                ));
            }
            updated += 1;
        }
        Ok(updated)
    }

    pub async fn add_search_tracks_to_playlist(
        &self,
        page: Arc<SongSearchPage>,
        keys: &[String],
        playlist_id: Option<String>,
        create_name: Option<String>,
        aggregate: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<(String, usize)> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let mut tracks = Vec::with_capacity(keys.len());
        for key in keys {
            let v = page
                .row_or_source(key)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "搜索结果已变化，请重新搜索",
                            "Search results changed; please search again",
                        )
                        .into(),
                    )
                })?;
            tracks.push(v.track.clone());
        }
        if aggregate {
            let db = self.app.db().clone();
            let pid = playlist_id.clone();
            let name = create_name.unwrap_or_default();
            return tokio::task::spawn_blocking(move || {
                let target = twilight_db::browse_actions::AggregateTarget::capture(
                    &db,
                    pid.as_deref(),
                    &name,
                )?;
                target.append(&db, tracks.into_iter().map(Ok), &cancel)
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))?
            .map_err(Into::into);
        }
        let mut local_records = Vec::new();
        for t in &tracks {
            if t["source"].as_str().unwrap_or("local") == "local"
                && let Some(rec) = page.local_records.get(&string(t, "id"))
            {
                local_records.push(rec.clone());
            }
        }
        if local_records.len() != tracks.len() {
            let target=if let Some(id)=playlist_id {
                twilight_db::playlist_batch::Target::Existing(id)
            } else {
                twilight_db::playlist_batch::Target::New(create_name.unwrap_or_default())
            };
            let db=self.app.db().clone();
            return tokio::task::spawn_blocking(move || {
                cancelled_for(&cancel,locale)?;
                twilight_db::playlist_batch::save(&db,&target,&tracks,None,false).map_err(Into::into)
            }).await.map_err(|e|CoreError::Conflict(e.to_string()))?;
        }
        let db = self.app.db().clone();
        let pid = playlist_id;
        let name = create_name.unwrap_or_default();
        tokio::task::spawn_blocking(move || {
            twilight_db::personal::append_tracks_to_manual_playlist_cancellable(
                &db,
                pid.as_deref(),
                &name,
                &local_records,
                Some(&cancel),
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
        .map_err(Into::into)
    }

    pub async fn add_search_tracks_to_provider_playlist(
        &self,
        page: Arc<SongSearchPage>,
        keys: &[String],
        playlist_id: Value,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<usize> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let providers = self.plugin_manager.list_registered_providers().await;
        let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for key in keys {
            let v = page
                .row_or_source(key)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "搜索结果已变化，请重新搜索",
                            "Search results changed; please search again",
                        )
                        .into(),
                    )
                })?;
            let pid = if !v.track["ncmSongId"].is_null() {
                "ncm".to_string()
            } else if !v.local && v.source != "network" {
                v.source.clone()
            } else {
                continue;
            };
            let tid = if !v.track["ncmSongId"].is_null() {
                v.track["ncmSongId"].clone()
            } else {
                v.track["id"].clone()
            };
            grouped.entry(pid).or_default().push(tid);
        }
        if grouped.is_empty() {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    locale,
                    "所选曲目中没有可写入在线歌单的歌曲",
                    "Selected tracks have no songs writable to an online playlist",
                )
                .into(),
            ));
        }
        let mut added = 0usize;
        for (pid, ids) in grouped {
            let reg = providers
                .iter()
                .find(|p| {
                    p.id == pid
                        && p.supported_methods
                            .iter()
                            .any(|m| m == "addTracksToPlaylist")
                })
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "当前音源不支持添加歌曲到歌单",
                            "Current audio source does not support adding tracks to playlists",
                        )
                        .into(),
                    )
                })?;
            for chunk in ids.chunks(200) {
                cancelled_for(&cancel, locale)?;
                let res = self
                    .plugin_manager
                    .invoke_provider(
                        &reg.plugin_id,
                        &reg.id,
                        "addTracksToPlaylist",
                        &[playlist_id.clone(), Value::Array(chunk.to_vec())],
                        None,
                    )
                    .await?;
                if res == Value::Bool(false) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "音源未确认添加歌单操作",
                            "Provider did not confirm adding to playlist",
                        )
                        .into(),
                    ));
                }
                added += chunk.len();
            }
        }
        Ok(added)
    }

    pub async fn delete_local_search_tracks(
        &self,
        page: Arc<SongSearchPage>,
        keys: &[String],
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<usize> {
        cancelled(&cancel)?;
        let mut ids = Vec::new();
        for key in keys {
            if let Some(v) = page.row_or_source(key)
                && v.local
            {
                let id = string(&v.track, "id");
                if !id.is_empty() {
                    ids.push(id);
                }
            }
        }
        if ids.is_empty() {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "所选曲目中没有可从本地媒体库删除的歌曲",
                    "Selected tracks have no songs removable from the local library",
                )
                .into(),
            ));
        }
        let db = self.app.db().clone();
        tokio::task::spawn_blocking(move || twilight_db::library::remove_tracks(&db, &ids))
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))?
            .map_err(Into::into)
    }

    pub async fn resolve_search_track_mv(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
    ) -> CoreResult<Option<twilight_plugins::mv_media::ProviderMovie>> {
        let locale = self.app.resolved_locale();
        let variant = page
            .row_or_source(source_key)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "搜索结果已变化", "Search results changed").into(),
                )
            })?;
        if variant.local || variant.source == "network" {
            return Ok(None);
        }
        let providers = self.plugin_manager.list_registered_providers().await;
        let reg = providers
            .iter()
            .find(|p| p.id == variant.source && p.supported_methods.iter().any(|m| m == "getTrackMv"))
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "当前音源不支持 MV",
                        "Current audio source does not support MV",
                    )
                    .into(),
                )
            })?;
        let quality = ncm_quality_str(self.app.settings().snapshot().ncm_playback_quality);
        self.plugin_manager
            .resolve_provider_movie(&reg.plugin_id, &reg.id, &variant.track, quality, false)
            .await
            .map_err(Into::into)
    }

    async fn prepare_track_source(
        &self,
        provider_id: &str,
        local: bool,
        track: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<(QueueInsertItem, Option<String>)> {
        Ok(match Box::pin(self.prepare_scoped_source(provider_id, local, track, cancel)).await? {
            PreparedTrackSource::Recording(item) => (item, None),
            PreparedTrackSource::Locator { item, url, .. } => (item, url),
        })
    }
    pub(super) async fn prepare_scoped_source(
        &self,
        provider_id: &str,
        local: bool,
        mut track: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<PreparedTrackSource> {
        let mut expires = None;
        let mut active_url = None;
        if provider_id == "network" {
            let entry: NetworkEntry =
                serde_json::from_value(track["networkSource"]["entry"].clone())?;
            let profiles = self.network_sources.list_profiles().await?;
            let libraries = self.network_library_store.load_all().await?;
            if !profiles.iter().any(|p| p.id == entry.profile_id)
                || !libraries
                    .get(&entry.profile_id)
                    .is_some_and(|library| library.entries.contains(&entry))
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "网络资源已变化，请重新搜索",
                        "Network resource changed; please search again",
                    )
                    .into(),
                ));
            }
            self.cache_network_entries(std::slice::from_ref(&entry));
            track["streamUrl"] =
                build_network_entry_uri(&entry.profile_id, &entry.id, false).into();
        } else if !local {
            let locale = self.app.resolved_locale();
            let providers = self.plugin_manager.list_registered_providers().await;
            let provider = providers
                .iter()
                .find(|p| {
                    p.id == provider_id && p.health.as_ref().is_none_or(|h| h["available"] != false)
                })
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "当前音源不可用",
                            "Current audio source is unavailable",
                        )
                        .into(),
                    )
                })?;
            if !self
                .list_plugins()
                .await
                .iter()
                .any(|p| p.manifest.id == provider.plugin_id && p.enabled)
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "音源插件已停用", "Provider plugin is disabled")
                        .into(),
                ));
            }
            let quality = ncm_quality_str(self.app.settings().snapshot().ncm_playback_quality);
            if self.app.playback().native().is_some() && uses_native_search_reader(&provider.plugin_id, &provider.id) {
                // Opaque media tickets are not FFmpeg URLs. Prime before changing transport
                // so an unavailable account or recording cannot replace the current queue.
                let item = provider_audio::queue_item_for(&track, &provider.id, &provider.plugin_id, quality, locale)?;
                let host = self.network_input_provider.provider_audio.get()
                    .ok_or_else(|| CoreError::Conflict(crate::i18n::pick(locale, "原生音源读取器未就绪", "Native provider audio reader is not ready").into()))?;
                tokio::select! {
                    biased;
                    _ = cancellation(cancel) => return Err(CoreError::Conflict(crate::i18n::pick(locale, "已取消准备播放", "Cancelled preparing playback").into())),
                    result = host.prime(&item) => result?,
                }
                cancelled_for(cancel, locale)?;
                return Ok(PreparedTrackSource::Recording(item));
            }
            let result = self
                .plugin_manager
                .invoke_provider(
                    &provider.plugin_id,
                    &provider.id,
                    "getPlaybackUrl",
                    &[
                        track.clone(),
                        json!({"quality":quality,"_twilightSourceIdentity":true}),
                    ],
                    None,
                )
                .await?;
            expires = Some(
                result["providerSource"]["expiresAt"]
                    .as_i64()
                    .unwrap_or_else(|| now_epoch_ms() + 480_000),
            );
            let url = result["streamUrl"]
                .as_str()
                .or_else(|| result["url"].as_str())
                .or_else(|| result.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "音源未返回可播放地址",
                            "Provider did not return a playable URL",
                        )
                        .into(),
                    )
                })?
                .to_owned();
            let current = self.plugin_manager.list_registered_providers().await;
            if !current.iter().any(|p| {
                p.id == provider.id
                    && p.plugin_id == provider.plugin_id
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            }) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源已变化，已取消播放",
                        "Audio source changed; playback cancelled",
                    )
                    .into(),
                ));
            }
            track["streamUrl"] = url.clone().into();
            active_url = Some(url);
        }
        cancelled_for(cancel, self.app.resolved_locale())?;
        if !local {
            track["playlistSourceSnapshot"] = true.into();
        }
        let item = QueueInsertItem {
            track_id: string(&track, "id"),
            snapshot_json: (!local).then(|| track.to_string()),
        };
        Ok(PreparedTrackSource::Locator { item, url: active_url, expires })
    }
    async fn execute_search_track(
        &self,
        page: Arc<SongSearchPage>,
        source_key: &str,
        cancel: Arc<AtomicBool>,
        append: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        let variant = page
            .row_or_source(source_key)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "搜索音源已不存在", "Search source no longer exists")
                        .into(),
                )
            })?;
        if !variant.provider_available {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "当前音源不可用", "Current audio source is unavailable")
                    .into(),
            ));
        }
        let expected = self.app.playback().snapshot();
        let track = variant.track.clone();
        let local_record = if variant.local {
            page.local_records.get(&string(&track, "id")).cloned()
        } else {
            None
        };
        if variant.local && local_record.is_none() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "本地歌曲已不存在", "Local track no longer exists")
                    .into(),
            ));
        }
        let (item, active_url) = self
            .prepare_track_source(&variant.source, variant.local, track, &cancel)
            .await?;
        let app = self.app.clone();
        let becomes_active =
            !append || expected.window.as_ref().is_none_or(|w| w.current.is_none());
        let result = tokio::task::spawn_blocking(move || {
            if append {
                return app.playback().enqueue_search_item(
                    &expected,
                    page.library_revision,
                    &page.version_stamp,
                    &item,
                    local_record.as_ref(),
                    &cancel,
                );
            }
            app.playback().play_search_item(
                &expected,
                page.library_revision,
                &page.version_stamp,
                &item,
                local_record.as_ref(),
                &cancel,
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        if becomes_active {
            self.plugin_manager
                .set_active_playback_url(active_url)
                .await;
        }
        Ok(result)
    }
    pub async fn search_songs(
        &self,
        request: SongSearchRequest,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<SongSearchPage> {
        let scope = if request.local_only {
            SongSearchScope::Local
        } else {
            SongSearchScope::All
        };
        self.search_songs_scoped(request, scope, cancel).await
    }

    pub async fn search_songs_scoped(
        &self,
        request: SongSearchRequest,
        scope: SongSearchScope,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<SongSearchPage> {
        let locale = self.app.resolved_locale();
        cancelled_for(&cancel, locale)?;
        if !(1..=100).contains(&request.limit) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "搜索分页无效",
                "Invalid search pagination",
            )));
        }
        let db = self.app.db().clone();
        let local_request = request.clone();
        let local_cancel = cancel.clone();
        let local_scope = scope.clone();
        let page = tokio::task::spawn_blocking(move || {
            let query = if matches!(local_scope, SongSearchScope::Provider(_)) {
                ""
            } else {
                &local_request.query
            };
            let search = if local_scope == SongSearchScope::Local {
                local::local_page
            } else {
                local::page
            };
            search(
                &db,
                query,
                local_request.offset,
                local_request.limit,
                Some(&local_cancel),
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        cancelled_for(&cancel, locale)?;
        let mut items = page
            .items
            .iter()
            .map(|(_, data)| {
                Variant::new(
                    data.clone(),
                    None,
                    Some(crate::i18n::pick(locale, "本地音乐", "Local Music")),
                    true,
                    1.,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut total = page.total;
        let mut has_more = page.has_more;
        let mut health = BTreeMap::new();
        if scope != SongSearchScope::Local {
            let mut activation = tokio::task::JoinSet::new();
            for plugin in self.list_plugins().await.into_iter().filter(|p| {
                p.enabled
                    && p.manifest
                        .plugin_type
                        .contains(&TwilightPluginType::Provider)
            }) {
                let manager = self.plugin_manager.clone();
                activation.spawn(async move {
                    let result = manager.ensure_plugin_active(&plugin.manifest.id).await;
                    (plugin, result)
                });
            }
            while !activation.is_empty() {
                tokio::select! {
                    _=cancellation(&cancel)=>{activation.detach_all();return Err(CoreError::Conflict(crate::i18n::pick(locale, "搜索已取消", "Search cancelled").into()));}
                    result=activation.join_next()=>{let (plugin,result)=result.unwrap().map_err(|e|CoreError::Conflict(e.to_string()))?;if let Err(error)=result{
                        let id=format!("plugin:{}",plugin.manifest.id);
                        health.insert(id.clone(),SearchProviderHealth{provider_id:id,provider_name:plugin.manifest.name,available:false,searchable:true,result_count:0,last_error:Some(error.to_string()),plugin_status:Some("failed".into()),success_rate:None,playback_url_success_rate:None,playback_url_last_error:None,last_checked_at:None});
                    }}
                }
            }
            let profiles = self.network_sources.list_profiles().await?;
            let libraries = self.network_library_store.load_all().await?;
            let (network, network_total) = if scope == SongSearchScope::All {
                network_page_for(&profiles, &libraries, &request, locale)?
            } else {
                (Vec::new(), 0)
            };
            total += network_total;
            has_more |= network_total > request.offset.saturating_add(request.limit);
            items.extend(network);
            let providers = self.plugin_manager.list_registered_providers().await;
            if let SongSearchScope::Provider(id) = &scope
                && !providers.iter().any(|p| &p.id == id)
            {
                return Err(CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "当前音源不可用，请重新选择音源",
                        "Current audio source is unavailable; please select another source",
                    )
                    .into(),
                ));
            }
            let mut tasks = tokio::task::JoinSet::new();
            for provider in &providers {
                let h = provider.health.as_ref().unwrap_or(&Value::Null);
                let playback = &h["methodStats"]["getPlaybackUrl"];
                let available = h["available"] != false;
                let searchable = provider
                    .capabilities
                    .contains(&TwilightMediaProviderCapability::Search)
                    && provider
                        .supported_methods
                        .iter()
                        .any(|m| m == "searchSongs");
                health.insert(
                    provider.id.clone(),
                    SearchProviderHealth {
                        provider_id: provider.id.clone(),
                        provider_name: provider.name.clone(),
                        available,
                        searchable,
                        result_count: 0,
                        last_error: h["lastError"].as_str().map(str::to_owned),
                        plugin_status: h["pluginStatus"].as_str().map(str::to_owned),
                        success_rate: h["successRate"].as_f64(),
                        playback_url_success_rate: playback["successRate"].as_f64(),
                        playback_url_last_error: playback["lastError"].as_str().map(str::to_owned),
                        last_checked_at: h["lastCheckedAt"].as_str().map(str::to_owned),
                    },
                );
                let selected =
                    !matches!(&scope, SongSearchScope::Provider(id) if id != &provider.id);
                if selected
                    && matches!(scope, SongSearchScope::Provider(_))
                    && (!available || !searchable)
                {
                    return Err(CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("{} 的搜索不可用", provider.name),
                        crate::i18n::AppLocale::EnUs => {
                            format!("Search is unavailable for {}", provider.name)
                        }
                    }));
                }
                if !available || !searchable || !selected || request.query.trim().is_empty() {
                    continue;
                }
                let provider = provider.clone();
                let manager = self.plugin_manager.clone();
                let request = request.clone();
                tasks.spawn(async move {
                    let result = manager
                        .invoke_provider(
                            &provider.plugin_id,
                            &provider.id,
                            "searchSongs",
                            &[
                                json!(request.query.trim()),
                                json!(request.limit),
                                json!(request.offset),
                            ],
                            None,
                        )
                        .await;
                    (provider, result)
                });
            }
            // Cancellation returns promptly while existing RPCs finish their own idle bookkeeping.
            let mut completed = BTreeMap::new();
            while !tasks.is_empty() {
                tokio::select! {
                    _=cancellation(&cancel)=>{tasks.detach_all();return Err(CoreError::Conflict(crate::i18n::pick(locale, "搜索已取消", "Search cancelled").into()));}
                    result=tasks.join_next()=>{let (provider,result)=result.unwrap().map_err(|e|CoreError::Conflict(e.to_string()))?;completed.insert(provider.id.clone(),(provider,result));}
                }
            }
            for provider in &providers {
                let Some((_, result)) = completed.remove(&provider.id) else {
                    continue;
                };
                let state = health.get_mut(&provider.id).unwrap();
                let result = result.map_err(|e| e.to_string()).and_then(|value| {
                    let values = value["items"].as_array().ok_or_else(|| {
                        crate::i18n::pick(
                            locale,
                            "音源搜索返回格式无效",
                            "Provider search response format is invalid",
                        )
                    })?;
                    let count = value["total"].as_u64().ok_or_else(|| {
                        crate::i18n::pick(
                            locale,
                            "音源搜索缺少真实总量",
                            "Provider search response is missing total count",
                        )
                    })? as usize;
                    let reliability = state
                        .playback_url_success_rate
                        .or(state.success_rate)
                        .unwrap_or(1.);
                    let variants = values
                        .iter()
                        .take(request.limit)
                        .map(|track| {
                            Variant::new(
                                track.clone(),
                                Some(&provider.id),
                                Some(&provider.name),
                                true,
                                reliability,
                            )
                            .map_err(|e| e.to_string())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok((variants, count, values.len()))
                });
                match result {
                    Ok((variants, count, result_count)) => {
                        state.result_count = result_count;
                        total += count;
                        has_more |= count > request.offset.saturating_add(request.limit);
                        items.extend(variants);
                    }
                    Err(error) => {
                        if matches!(scope, SongSearchScope::Provider(_)) {
                            return Err(CoreError::Conflict(format!("{}：{error}", provider.name)));
                        }
                        state.available = false;
                        state.last_error = Some(error);
                    }
                }
            }
            cancelled_for(&cancel, locale)?;
            if profiles != self.network_sources.list_profiles().await?
                || libraries != self.network_library_store.load_all().await?
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "网络音源在搜索期间发生变化，请重试",
                        "Network audio sources changed during search; please retry",
                    )
                    .into(),
                ));
            }
            let current = self.plugin_manager.list_registered_providers().await;
            if providers
                .iter()
                .map(|p| (&p.id, &p.plugin_id, &p.capabilities))
                .collect::<Vec<_>>()
                != current
                    .iter()
                    .map(|p| (&p.id, &p.plugin_id, &p.capabilities))
                    .collect::<Vec<_>>()
            {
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
        let (items, logical_items) = if scope == SongSearchScope::All {
            merge_results(items, &page.versions, &request.query)?
        } else {
            let logical = logical_tracks::build(items.clone(), &page.versions)?;
            (items, logical)
        };
        let db = self.app.db().clone();
        let revision = page.library_revision;
        let stamp = page.version_stamp.clone();
        tokio::task::spawn_blocking(move || local::confirm(&db, revision, &stamp))
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??;
        cancelled(&cancel)?;
        Ok(SongSearchPage {
            items,
            logical_items,
            health,
            total,
            has_more,
            library_revision: page.library_revision,
            version_stamp: page.version_stamp,
            local_query_ids: page.local_query_ids,
            local_records: page
                .items
                .into_iter()
                .map(|(record, _)| (record.id.clone(), record))
                .collect(),
        })
    }
}
