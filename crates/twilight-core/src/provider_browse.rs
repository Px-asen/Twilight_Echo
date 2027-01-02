//! Provider display sessions use the same Portable Core page, sort, group and cursor logic
//! as Electron. Its private page files live in a temporary SQLite database. No plugin gets
//! a database or filesystem port, and a stale account cannot reopen another user's page.
use super::{TwilightRuntime, music_search::cancellation, provider_audio};
use crate::{CoreError, CoreResult, PlaybackCoordinatorState, PlaybackOrderMode};
use parking_lot::Mutex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use twilight_db::queue::{QueueInsertItem, QueueOrder};
use twilight_plugins::metadata_realm::{MetadataPort, PortableRealm};

#[path="analytics_playback.rs"] mod analytics_playback;
#[path="history_stream_sources.rs"] mod history_stream_sources;
#[path = "discovery_seed.rs"]
mod discovery_seed;
#[path = "browse_operations.rs"]
mod operations;
pub use operations::{BrowseCommand, BrowseMenuInfo, BrowseReceipt, BrowseSelection};

const METHODS: &[&str] = &[
    "fetchPlaylistTracks",
    "fetchPlaylistTracksPage",
    "fetchLikedTracks",
    "fetchLikedTracksPage",
    "fetchAlbumTracks",
    "fetchArtistTopSongs",
    "fetchRecommendSongs",
    "fetchPersonalFm",
    "fetchRecentSongs",
    "fetchPlayRecords",
    "searchSongs",
];

struct Pages(Mutex<Connection>);
impl Pages {
    fn new() -> CoreResult<Self> {
        let c = Connection::open("").map_err(twilight_db::DbError::from)?;
        c.execute_batch("CREATE TABLE pages(path TEXT PRIMARY KEY, parent TEXT NOT NULL, name TEXT NOT NULL, directory INTEGER NOT NULL, content TEXT) STRICT;CREATE INDEX children ON pages(parent);").map_err(twilight_db::DbError::from)?;
        Ok(Self(Mutex::new(c)))
    }
    fn dispatch(&self, q: &Value, locale: crate::i18n::AppLocale) -> Result<Value, String> {
        let path = q["path"]
            .as_str()
            .ok_or_else(|| crate::i18n::pick(locale, "缺少页面标识", "Missing page identifier"))?
            .replace('\\', "/");
        let path = path.trim_end_matches('/');
        if !(path == "browse" || path.starts_with("browse/"))
            || path
                .split('/')
                .any(|s| s == ".." || s == "." || s.is_empty())
        {
            return Err(
                crate::i18n::pick(locale, "无效页面标识", "Invalid page identifier").into(),
            );
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let db = self.0.lock();
        let result: rusqlite::Result<Value> = (|| {
            Ok(match q["op"].as_str() {
                Some("mkdir") => {
                    db.execute(
                        "INSERT OR IGNORE INTO pages VALUES(?1,?2,?3,1,NULL)",
                        params![path, parent, name],
                    )?;
                    Value::Null
                }
                Some("get") => db
                    .query_row(
                        "SELECT content FROM pages WHERE path=?1 AND directory=0",
                        [path],
                        |r| r.get::<_, String>(0),
                    )?
                    .into(),
                Some("put") => {
                    db.execute(
                        "INSERT OR REPLACE INTO pages VALUES(?1,?2,?3,0,?4)",
                        params![
                            path,
                            parent,
                            name,
                            q["args"][0].as_str().ok_or(rusqlite::Error::InvalidQuery)?
                        ],
                    )?;
                    Value::Null
                }
                Some("rename") => {
                    let to = q["args"][0]
                        .as_str()
                        .ok_or(rusqlite::Error::InvalidQuery)?
                        .replace('\\', "/");
                    let (p, n) = to.rsplit_once('/').ok_or(rusqlite::Error::InvalidQuery)?;
                    if p != parent || n.is_empty() || matches!(n, "." | "..") {
                        return Err(rusqlite::Error::InvalidQuery);
                    }
                    if db.execute(
                        "UPDATE OR REPLACE pages SET path=?1,name=?2 WHERE path=?3 AND directory=0",
                        params![to, n, path],
                    )? != 1
                    {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                    Value::Null
                }
                Some("readdir") => {
                    let mut st = db.prepare_cached(
                        "SELECT name,directory FROM pages WHERE parent=?1 ORDER BY name",
                    )?;
                    Value::Array(st.query_map([path],|r|Ok(json!({"name":r.get::<_,String>(0)?,"directory":r.get::<_,bool>(1)?})))?.collect::<rusqlite::Result<Vec<_>>>()?)
                }
                Some("rm") => {
                    db.execute(
                        "DELETE FROM pages WHERE path=?1 OR substr(path,1,length(?1)+1)=?1||'/'",
                        [path],
                    )?;
                    Value::Null
                }
                _ => return Err(rusqlite::Error::InvalidQuery),
            })
        })();
        result.map_err(|_| {
            crate::i18n::pick(
                locale,
                "浏览页面读写失败，请重新打开",
                "Failed to read or write browse page; please reopen",
            )
            .into()
        })
    }
}
pub(super) struct Service {
    realm: Arc<PortableRealm>,
    next: AtomicU64,
}
#[derive(Debug, Clone)]
pub struct ProviderBrowse {
    pub id: String,
    pub provider: String,
    pub plugin: String,
    pub(super) context: String,
    owner: String,
    // Only an internally seeded, owner-private history session can lack an account.
    local_history: Option<([i64;2],Value)>,
    playlist_id: Option<Value>,
    pub(super) station: Option<Value>,
}

fn playlist_id(source: &Value) -> Option<Value> {
    if !matches!(source["method"].as_str(), Some("fetchPlaylistTracks" | "fetchPlaylistTracksPage")) {
        return None;
    }
    let id = &source["args"][0];
    (id.is_number() || id.as_str().is_some_and(|s| !s.trim().is_empty())).then(|| id.clone())
}

#[test]
fn playlist_origin_preserves_provider_id_types_and_excludes_other_collections() {
    for method in ["fetchPlaylistTracks", "fetchPlaylistTracksPage"] {
        for id in [json!("007"), json!(7)] {
            assert_eq!(playlist_id(&json!({"method":method,"args":[id,false]})), Some(id));
        }
    }
    assert_eq!(playlist_id(&json!({"method":"fetchAlbumTracks","args":[7]})), None);
    assert_eq!(playlist_id(&json!({"method":"fetchPlaylistTracks","args":[""]})), None);
}
#[derive(Debug, Clone)]
pub struct ProviderBrowseWindow {
    pub scope: ProviderBrowse,
    pub items: Vec<Value>,
    pub positions: Vec<usize>,
    pub offset: usize,
    pub total: usize,
    /// False when the provider has more pages but has not supplied an exact total yet.
    pub total_known: bool,
    pub loaded: usize,
    pub complete: bool,
    pub duration: f64,
}
#[derive(Debug, Clone)]
pub struct ProviderBrowseRows {
    pub rows: Vec<Value>,
    pub loaded: usize,
    pub complete: bool,
    pub offset: usize,
    pub total_rows: usize,
    pub filtered_total: usize,
    pub duration: f64,
}
struct Sources {
    live:history_stream_sources::LiveHistory,
    network: Option<std::collections::HashMap<(String, String), super::NetworkEntry>>,
    identities: std::collections::HashMap<String, String>,
    quality: &'static str,
}
impl Sources {
    fn new(scope: &ProviderBrowse, q: crate::settings::NcmPlaybackQuality) -> Self {
        Self {
            live:Default::default(),network: None,
            identities: std::collections::HashMap::from([(
                scope.provider.clone(),
                scope.plugin.clone(),
            )]),
            quality: super::ncm_quality_str(q),
        }
    }
}
struct Cancel {
    realm: Arc<PortableRealm>,
    id: u64,
    armed: bool,
}
impl Drop for Cancel {
    fn drop(&mut self) {
        if self.armed
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let realm = self.realm.clone();
            let id = self.id;
            rt.spawn(async move {
                let _ = realm.act("cancel", json!({"request":id})).await;
            });
        }
    }
}
impl TwilightRuntime {
    async fn browse_service(&self) -> CoreResult<Arc<Service>> {
        let mut slot = self.provider_browse.lock().await;
        if self.metadata_stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "播放器正在关闭",
                    "Player is shutting down",
                )
                .into(),
            ));
        }
        if let Some(s) = slot.as_ref() {
            return Ok(s.clone());
        }
        let pages = Arc::new(Pages::new()?);
        let pm = self.plugin_manager.clone();
        let settings = self.app.settings().clone();
        let port: MetadataPort = Arc::new(move |op, q| {
            let pm = pm.clone();
            let pages = pages.clone();
            let locale = settings.resolved_locale();
            Box::pin(async move {
                match op.as_str() {
                    "store" => tokio::task::spawn_blocking(move || pages.dispatch(&q, locale))
                        .await
                        .map_err(|_| crate::i18n::pick(locale, "浏览服务已关闭", "Browse service is closed"))?,
                    "provider" => {
                        let (id, m) = (
                            q["providerId"]
                                .as_str()
                                .ok_or_else(|| crate::i18n::pick(locale, "缺少音源", "Missing audio source"))?,
                            q["method"]
                                .as_str()
                                .ok_or_else(|| crate::i18n::pick(locale, "缺少读取操作", "Missing read operation"))?,
                        );
                        let (p, stamp) = pm
                            .browse_identity(id)
                            .await
                            .map_err(|_| crate::i18n::pick(locale, "无法读取音源", "Unable to read audio source"))?
                            .ok_or_else(|| crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable"))?;
                        if q["context"] != stamp
                            || !METHODS.contains(&m)
                            || !p.supported_methods.iter().any(|v| v == m)
                        {
                            return Err(crate::i18n::pick(
                                locale,
                                "浏览账号或来源已改变，请重新打开页面",
                                "Browse account or source changed; please reopen the page",
                            )
                            .into());
                        }
                        let value = pm
                            .invoke_provider(
                                &p.plugin_id,
                                id,
                                m,
                                q["args"].as_array().ok_or_else(|| {
                                    crate::i18n::pick(locale, "缺少读取参数", "Missing read arguments")
                                })?,
                                None,
                            )
                            .await
                            .map_err(|_| {
                                crate::i18n::pick(locale, "音源未能读取歌曲", "Provider failed to read tracks")
                            })?;
                        if !pm
                            .browse_identity(id)
                            .await
                            .map_err(|_| crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable"))?
                            .is_some_and(|(_, s)| s == stamp)
                        {
                            return Err(crate::i18n::pick(
                                locale,
                                "浏览账号或来源已改变，请重新打开页面",
                                "Browse account or source changed; please reopen the page",
                            )
                            .into());
                        }
                        Ok(value)
                    }
                    _ => Err(crate::i18n::pick(
                        locale,
                        "不支持的浏览操作",
                        "Unsupported browse operation",
                    )
                    .into()),
                }
            })
        });
        let service = Arc::new(Service {
            realm: Arc::new(PortableRealm::start_browse(self.http.clone(), port).await?),
            next: AtomicU64::new(1),
        });
        *slot = Some(service.clone());
        Ok(service)
    }
    async fn browse_call(
        &self,
        scope: &ProviderBrowse,
        op: &str,
        payload: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let locale = self.app.resolved_locale();
        let s = self.browse_service().await?;
        let ctx = if scope.local_history.is_some() {
            // A local snapshot can only be opened without a provider source. Row playback
            // still resolves the actual registered provider or trusted local library ID.
            if !matches!(op, "browse.open" | "browse.page" | "browse.append" | "browse.locate" | "browse.release")
                || (op == "browse.open" && payload.get("source").is_some())
            {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "本地历史不接受在线浏览请求",
                    "Local history does not accept online browse requests",
                )));
            }
            Some(scope.context.clone())
        } else {
            let ctx = self.plugin_manager.browse_identity(&scope.provider).await?.map(|(_, s)| s);
            if op != "browse.release" && ctx.as_deref() != Some(&scope.context) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "浏览账号或来源已改变，请重新打开页面",
                        "Browse account or source changed; please reopen the page",
                    )
                    .into(),
                ));
            }
            ctx
        };
        let id = s.next.fetch_add(1, Ordering::Relaxed);
        let mut guard = Cancel {
            realm: s.realm.clone(),
            id,
            armed: true,
        };
        let q = json!({"owner":scope.owner,"provider":scope.provider,"context":ctx,"request":id,"payload":payload});
        let result = tokio::select! {biased;_=cancellation(cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "浏览操作已取消", "Browse operation cancelled").into())),r=s.realm.act(op,q)=>r?};
        guard.armed = false;
        Ok(result)
    }
    /// Only queues created from an identified provider playlist have a return target.
    pub fn queue_playlist_origin(&self, queue_id: &str) -> CoreResult<Option<(String, Value)>> {
        let raw: Option<String> = self.app.db().read(|c| {
            use rusqlite::OptionalExtension;
            Ok(c.query_row(
                "SELECT source_meta_json FROM queues WHERE id=?1 AND source_kind='streaming'",
                [queue_id],
                |r| r.get::<_, Option<String>>(0),
            ).optional()?.flatten())
        })?;
        let Some(raw) = raw else { return Ok(None) };
        let meta: Value = serde_json::from_str(&raw)?;
        let Some(provider) = meta["providerId"].as_str().filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        Ok(meta.get("playlistId").filter(|id| id.is_number() || id.is_string())
            .map(|id| (provider.to_owned(), id.clone())))
    }

    pub async fn open_provider_browse(
        &self,
        source: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        self.open_browse_for(source, None, cancel).await
    }
    pub(super) async fn open_browse_for(
        &self,
        source: Value,
        expected: Option<&str>,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let locale = self.app.resolved_locale();
        let provider = source["providerId"]
            .as_str()
            .ok_or_else(|| CoreError::invalid_arg(crate::i18n::pick(locale, "缺少音源", "Missing audio source")))?;
        let (p, context) = self
            .plugin_manager
            .browse_identity(provider)
            .await?
            .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into()))?;
        if expected.is_some_and(|s| s != context) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "浏览账号或音源已变化，请重新打开页面",
                    "Browse account or audio source changed; please reopen the page",
                )
                .into(),
            ));
        }
        let mut scope = ProviderBrowse {
            id: String::new(),
            provider: provider.to_string(),
            plugin: p.plugin_id,
            context,
            owner: uuid::Uuid::new_v4().to_string(),
            local_history: None,
            playlist_id: playlist_id(&source),
            station: None,
        };
        let session = self
            .browse_call(&scope, "browse.open", json!({"source":source}), cancel)
            .await?;
        scope.id = session["id"]
            .as_str()
            .ok_or_else(|| CoreError::Conflict(crate::i18n::pick(locale, "音源未打开", "Audio source is not open").into()))?
            .into();
        // Opening the scope has already read a provider page. Do not wait for
        // more network round trips just to fill a 200-row UI window.
        let first = session["loaded"].as_u64().unwrap_or(0).clamp(1, 200) as usize;
        let result = self
            .provider_browse_window(&scope, 0, first, &json!({}), cancel)
            .await;
        if result.is_err() {
            let _ = self.close_provider_browse(&scope).await;
        }
        result
    }
    pub async fn provider_browse_window(
        &self,
        scope: &ProviderBrowse,
        offset: usize,
        limit: usize,
        ordering: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let mut q = json!({"id":scope.id,"offset":offset,"limit":limit});
        copy_options(ordering, &mut q);
        let mut v = self.browse_call(scope, "browse.page", q, cancel).await?;
        let loaded = v["loaded"].as_u64().unwrap_or(0) as usize;
        let complete = v["complete"] == true;
        let total_known = v["total"].is_number() || complete;
        let total = v["filteredTotal"]
            .as_u64()
            .map(|n| n as usize)
            .unwrap_or(loaded);
        Ok(ProviderBrowseWindow {
            scope: scope.clone(),
            items: serde_json::from_value(v["items"].take())?,
            positions: serde_json::from_value(v["positions"].take())?,
            offset,
            total,
            total_known,
            loaded,
            complete,
            duration: v["duration"].as_f64().unwrap_or(0.),
        })
    }
    /// Verify both the live account and ownership of the retained session. A
    /// non-empty snapshot always has row zero locally, including after filters.
    pub async fn cached_browse_is_current(&self, scope: &ProviderBrowse, cancel: &AtomicBool) -> bool {
        self.provider_browse_window(scope, 0, 1, &json!({}), cancel).await.is_ok()
    }
    /// Project the complete filtered session into video groups and 20-part pages.
    /// Returned track indices remain indices in browse.page, not display rows.
    pub async fn provider_browse_rows(
        &self,
        scope: &ProviderBrowse,
        offset: usize,
        ordering: &Value,
        groups: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseRows> {
        let mut query = json!({"id":scope.id,"offset":offset,"limit":200,"groups":groups});
        copy_options(ordering, &mut query);
        // The source browse window supplies group state but no currentTrackId.
        let mut result = self.browse_call(scope, "browse.rows", query, cancel).await?;
        Ok(ProviderBrowseRows {
            rows: serde_json::from_value(result["rows"].take())?,
            loaded: result["loaded"].as_u64().unwrap_or(0) as usize,
            complete: result["complete"] == true,
            offset,
            total_rows: result["totalRows"].as_u64().unwrap_or(0) as usize,
            filtered_total: result["filteredTotal"].as_u64().unwrap_or(0) as usize,
            duration: result["duration"].as_f64().unwrap_or(0.),
        })
    }
    /// Groups can compress hundreds of source tracks into one visible row. Advance
    /// the source cursor only until the requested display row exists.
    pub async fn visible_browse_rows(
        &self, scope: &ProviderBrowse, display: usize, order: &Value, groups: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseRows> {
        let mut query = order.clone();
        query["complete"] = false.into();
        loop {
            let rows = self.provider_browse_rows(scope, display / 200 * 200, &query, groups, cancel).await?;
            if rows.complete || display < rows.total_rows { return Ok(rows); }
            self.provider_browse_window(scope, rows.loaded, 1, &json!({}), cancel).await?;
        }
    }
    /// Locate in the complete filtered snapshot, without selecting a row or changing playback.
    pub async fn locate_browse_track(&self, scope:&ProviderBrowse, id:&str, ordering:&Value, cancel:&AtomicBool)->CoreResult<Option<usize>> {
        let mut q=json!({"id":scope.id,"trackId":id,"offset":0,"limit":1,"complete":true});
        copy_options(ordering,&mut q);
        let v=self.browse_call(scope,"browse.locate",q,cancel).await?;
        let i=v["position"].as_i64().ok_or_else(||CoreError::Conflict(crate::i18n::pick(self.app.resolved_locale(), "无效的定位结果", "Invalid locate result").into()))?;
        Ok(usize::try_from(i).ok())
    }
    pub async fn close_provider_browse(&self, scope: &ProviderBrowse) -> CoreResult<()> {
        self.browse_call(
            scope,
            "browse.release",
            json!({"ids":[scope.id]}),
            &AtomicBool::new(false),
        )
        .await?;
        Ok(())
    }
    async fn browse_item(
        &self,
        fallback: &str,
        track: &Value,
        sources: &mut Sources,
    ) -> CoreResult<(QueueInsertItem, bool)> {
        let locale = self.app.resolved_locale();
        let source = track["source"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback);
        let granted = source != "local" && source != "network";
        let item = if source == "local" {
            // Accept a library identity, never the filesystem address supplied by a plugin.
            let id = track["id"]
                .as_str()
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "缺少本地曲目标识",
                        "Missing local track identifier",
                    ))
                })?;
            let tr = twilight_db::library::get_track_by_id(self.app.db(), id)?
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "本地曲目已不存在",
                            "Local track no longer exists",
                        )
                        .into(),
                    )
                })?;
            QueueInsertItem {
                track_id: tr.id,
                snapshot_json: None,
            }
        } else if source == "network" {
            if sources.network.is_none() {
                let profiles = self
                    .network_sources
                    .list_profiles()
                    .await?
                    .into_iter()
                    .map(|p| p.id)
                    .collect::<std::collections::HashSet<_>>();
                sources.network = Some(
                    self.network_library_store
                        .load_all()
                        .await?
                        .into_iter()
                        .filter(|(id, _)| profiles.contains(id))
                        .flat_map(|(_, lib)| {
                            lib.entries
                                .into_iter()
                                .filter(|e| e.kind == twilight_network::NetworkEntryKind::Audio)
                                .map(|e| ((e.profile_id.clone(), e.id.clone()), e))
                        })
                        .collect(),
                );
            }
            let binding = &track["networkSource"];
            let id = binding["entry"]["id"]
                .as_str()
                .or(track["networkEntryId"].as_str())
                .unwrap_or_default();
            let profile = binding["profileId"]
                .as_str()
                .or(track["profileId"].as_str())
                .unwrap_or_default();
            let entry = sources
                .network
                .as_ref()
                .and_then(|m| m.get(&(profile.to_owned(), id.to_owned())))
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "网络曲目已不存在",
                            "Network track no longer exists",
                        )
                        .into(),
                    )
                })?;
            self.cache_network_entries(std::slice::from_ref(entry));
            Self::network_queue_item(entry, super::build_network_entry_uri(profile, id, false))
        } else {
            let plugin = if let Some(id) = sources.identities.get(source) {
                id.clone()
            } else {
                let (p, _) = self
                    .plugin_manager
                    .browse_identity(source)
                    .await?
                    .ok_or_else(|| {
                        CoreError::NotFound(match locale {
                            crate::i18n::AppLocale::ZhCn => format!("音源不可用：{source}"),
                            crate::i18n::AppLocale::EnUs => {
                                format!("Audio source is unavailable: {source}")
                            }
                        })
                    })?;
                sources
                    .identities
                    .insert(source.into(), p.plugin_id.clone());
                p.plugin_id
            };
            provider_audio::queue_item_for(track, source, &plugin, sources.quality, locale)?
        };
        Ok((item, granted))
    }
    /// Stage the full logical collection as identities. Prime only the selected source
    /// before replacing playback, so cancellation or a provider failure leaves the old song intact.
    pub async fn play_browse_recording(
        self: &Arc<Self>,
        scope: ProviderBrowse,
        selected_ordinal: usize,
        expected_id: String,
        ordering: Value,
        shuffle: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let expected=self.app.playback().snapshot();
        let history=scope.local_history.clone();
        let result=self.stage_displayed_recording(expected.clone(),scope,selected_ordinal,expected_id.clone(),ordering.clone(),shuffle,cancel.clone()).await;
        if !matches!(result,Err(CoreError::Db(twilight_db::DbError::StaleRevision{..}))) || expected_id.is_empty() {return result;}
        let Some((_,query))=history else{return result};
        if query["playlistId"]=="core:dashboard-recent" {return result;} // Never widen a six-record dashboard queue into the complete Recent page.
        // Only a stale history revision may be retried. A later user play/seek still wins via
        // the original transport epoch, and the selected recording must still match the query.
        let source=query["provider"].as_str().ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "无效的历史来源", "Invalid history source")))?;
        let options=serde_json::from_value(query["options"].clone())?;
        let (fresh,_)=self.open_recent_history(source,&options,&cancel).await?;
        let scope=fresh.scope;let action=async{
            let at=self.locate_browse_track(&scope,&expected_id,&ordering,&cancel).await?
                .ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "选中的歌曲已不在当前播放记录内", "Selected track is no longer in current playback history").into()))?;
            self.stage_displayed_recording(expected,scope.clone(),at,expected_id,ordering,shuffle,cancel).await
        }.await;
        let _=self.close_provider_browse(&scope).await;action
    }
    /// Commit the exact home shelf captured at the original gesture, even if a provider was slow.
    pub async fn play_dashboard_recording(self:&Arc<Self>, expected:PlaybackCoordinatorState, scope:ProviderBrowse,
        index:usize,id:String,cancel:Arc<AtomicBool>)->CoreResult<PlaybackCoordinatorState>{
        self.stage_displayed_recording(expected,scope,index,id,json!({}),false,cancel).await
    }
    async fn stage_displayed_recording(self:&Arc<Self>,expected:PlaybackCoordinatorState,scope:ProviderBrowse,
        selected_ordinal:usize,expected_id:String,ordering:Value,shuffle:bool,cancel:Arc<AtomicBool>)->CoreResult<PlaybackCoordinatorState>{
        let locale = self.app.resolved_locale();
        let mut staged = BufWriter::new(tempfile::tempfile()?);
        let mut delivered = 0;
        let mut chosen = None;
        let mut sources = Sources::new(&scope, self.app.settings().snapshot().ncm_playback_quality);
        loop {
            let mut complete = ordering.clone();
            complete["complete"] = true.into();
            let page = self
                .provider_browse_window(&scope, delivered, 200, &complete, &cancel)
                .await?;
            for track in &page.items {
                let (item,granted)=self.member_queue_item(&scope,track,&mut sources,delivered==selected_ordinal).await?;
                if delivered == selected_ordinal {
                    if !expected_id.is_empty() && track["id"].as_str() != Some(expected_id.as_str())
                    {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "选中的曲目已变化，请重新选择",
                                "Selected track changed; please re-select",
                            )
                            .into(),
                        ));
                    }
                    chosen = Some((granted, item.clone()));
                }
                serde_json::to_writer(&mut staged, &item)?;
                staged.write_all(b"\n")?;
                delivered += 1;
            }
            if delivered >= page.total {
                break;
            }
            if page.items.is_empty() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源分页未前进",
                        "Provider pagination did not advance",
                    )
                    .into(),
                ));
            }
        }
        let (granted, selected) = chosen.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "所选曲目不在当前列表",
                    "Selected track is not in the current list",
                )
                .into(),
            )
        })?;
        if granted {
            let host = self
                .network_input_provider
                .provider_audio
                .get()
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "音频服务未就绪", "Audio service is not ready")
                            .into(),
                    )
                })?;
            tokio::select! {biased;_=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "播放操作已取消", "Playback operation cancelled").into())),r=host.prime(&selected)=>r?}
        }
        if scope.local_history.is_none() && !self
            .plugin_manager
            .browse_identity(&scope.provider)
            .await?
            .is_some_and(|(_, s)| s == scope.context)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "浏览账号或来源已改变",
                    "Browse account or source changed",
                )
                .into(),
            ));
        }
        staged.flush()?;
        let mut file = staged.into_inner().map_err(|e| e.into_error())?;
        file.seek(SeekFrom::Start(0))?;
        let app = self.app.clone();
        let history=scope.local_history;
        let mut meta=history.as_ref().map(|(_,q)|q.clone()).unwrap_or_else(||json!({"providerId":scope.provider}));
        if let Some(station)=scope.station {meta["personalized"]=station;}
        else if let Some(id) = scope.playlist_id { meta["playlistId"] = id; }
        let meta=meta.to_string();
        tokio::task::spawn_blocking(move || {
            let mut rows = BufReader::new(file).lines();
            let mode=if shuffle{PlaybackOrderMode::Shuffle}else if expected.play_mode!=PlaybackOrderMode::Heart {expected.play_mode}else{PlaybackOrderMode::Sequential};
            let order=if mode==PlaybackOrderMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original};
            app.playback().play_prepared_list(&expected,&cancel,mode,|db|{
                let read=|_:usize|{
if cancel.load(Ordering::Acquire) {
                                return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                                    locale,
                                    "播放操作已取消",
                                    "Playback operation cancelled",
                                )));
                            }
                            let s = rows
                                .next()
                                .transpose()
                                .map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))?
                                .ok_or_else(|| {
                                    twilight_db::DbError::invalid_arg(crate::i18n::pick(
                                        locale,
                                        "暂存曲目不完整",
                                        "Staged track list is incomplete",
                                    ))
                                })?;
                            serde_json::from_str::<QueueInsertItem>(&s)
                                .map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))
                        
                };
                if let Some((revision,_))=history{
                    twilight_db::queue::create_recent_query_queue(db,delivered,selected_ordinal,order,crate::playback::to_queue_play_mode(mode),revision,&meta,read)
                }else{
                    twilight_db::queue::create_browse_queue_with_mode(db,delivered,selected_ordinal,order,crate::playback::to_queue_play_mode(mode),&meta,read)
                }
                })
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
}
impl Service {
    pub(super) async fn shutdown(&self) {
        self.realm.shutdown().await;
    }
}
fn copy_options(from: &Value, to: &mut Value) {
    for key in ["query", "sort", "seed", "direction", "complete"] {
        if let Some(v) = from.get(key) {
            to[key] = v.clone();
        }
    }
}
