//! Source resolution for the native current/next window. Queues retain recording identities,
//! not short-lived CDN addresses. Jumping to an unvisited page obtains a fresh audio grant.
use super::{IoRuntimeGuard, LocalFileSeekableStream};
use crate::{CoreError, CoreResult};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak, atomic::{AtomicBool, Ordering}},
};
use tae::SeekableInputStream;
use tokio::sync::{Mutex, watch};
use twilight_db::queue::{QueueEntryView, QueueInsertItem, QueuePlaybackWindow};
use twilight_plugins::{
    INTERNAL_NCM_PLUGIN_ID, PluginManager,
    mv_media::{MediaReader, RecordingCache, RecordingSource, media_http_status},
};
#[path="provider_audio/legacy_search.rs"] mod legacy_search;
#[path = "provider_audio/read_recovery.rs"]
mod read_recovery;
use read_recovery::Remote;
const PREFIX: &str = "twilight-provider://audio/";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Binding {
    provider_id: String,
    plugin_id: String,
    // Library history can outlive a registration. Only resolve the currently registered owner
    // on activation; queue construction must not fetch or use any recorded media URL.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    from_history: bool,
    quality: String,
    token: String,
}
#[derive(Clone)]
pub(super) struct Record {
    binding: Binding,
    dto: Value,
}
impl Record {
    fn read(raw: &str) -> Option<Self> {
        let mut dto: Value = serde_json::from_str(raw).ok()?;
        let binding: Binding =
            serde_json::from_value(dto.as_object_mut()?.remove("nativeProviderAudio")?).ok()?;
        if binding.provider_id.is_empty()
            || (binding.plugin_id.is_empty() && !binding.from_history)
            || binding.token.is_empty()
        {
            return None;
        }
        Some(Self { binding, dto })
    }
}
pub(super) fn queue_item(
    track: &Value,
    provider: &str,
    plugin: &str,
    quality: &str,
) -> CoreResult<QueueInsertItem> {
    queue_item_for(track, provider, plugin, quality, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn queue_item_for(
    track: &Value,
    provider: &str,
    plugin: &str,
    quality: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<QueueInsertItem> {
    make_queue_item(track, provider, plugin, quality, false, locale)
}
pub(super) fn history_queue_item(
    track: &Value,
    provider: &str,
    quality: &str,
) -> CoreResult<QueueInsertItem> {
    history_queue_item_for(track, provider, quality, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn history_queue_item_for(
    track: &Value,
    provider: &str,
    quality: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<QueueInsertItem> {
    make_queue_item(track, provider, "", quality, true, locale)
}
fn make_queue_item(
    track: &Value,
    provider: &str,
    plugin: &str,
    quality: &str,
    from_history: bool,
    locale: crate::i18n::AppLocale,
) -> CoreResult<QueueInsertItem> {
    let mut dto = track.clone();
    let id = dto["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "音源曲目标识为空",
                "Provider track ID is empty",
            ))
        })?
        .to_owned();
    let record = dto
        .as_object_mut()
        .ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "无效音源曲目",
                "Invalid provider track",
            ))
        })?;
    for key in [
        "streamUrl",
        "url",
        "audioUrl",
        "filePath",
        "portablePath",
        "cachedPath",
        "providerSource",
        "sacdSource",
        "networkSource",
        "headers",
        "referer",
        "queueEntryId",
        "nativeProviderAudio",
    ] {
        record.remove(key);
    }
    record.insert("source".into(), provider.into());
    record.insert("playlistSourceSnapshot".into(), true.into());
    record.insert(
        "nativeProviderAudio".into(),
        serde_json::to_value(Binding {
            provider_id: provider.into(),
            plugin_id: plugin.into(),
            from_history,
            quality: quality.into(),
            token: uuid::Uuid::new_v4().to_string(),
        })?,
    );
    Ok(QueueInsertItem {
        track_id: id,
        snapshot_json: Some(dto.to_string()),
    })
}
pub(crate) fn legacy_ticket(entry:&QueueEntryView)->bool{
    entry.snapshot_json.as_deref().is_some_and(|raw|!matches!(legacy_search::inspect(entry,raw,""),legacy_search::Legacy::NotApplicable))
}
pub(crate) fn source(entry: &QueueEntryView) -> Option<String> {
    let raw = entry.snapshot_json.as_deref()?;
    if !(raw.contains("\"nativeProviderAudio\"") && Record::read(raw).is_some()) && matches!(legacy_search::inspect(entry,raw,""),legacy_search::Legacy::NotApplicable){return None}
    Some(format!("{PREFIX}{}", entry.entry_id))
}
pub(crate) struct Slots {
    external_queues:RwLock<std::collections::HashMap<String,(twilight_db::TwilightDb,String)>>,
    legacy_quality:RwLock<&'static str>,
    active_open: parking_lot::Mutex<Option<(String, Option<String>)>>,
    electron_slots:RwLock<Vec<(String,String)>>,
    rows: RwLock<Vec<(String, Record)>>,
    analysis_files: RwLock<Vec<(String, PathBuf)>>,
    pub(crate) attached: AtomicBool,
    settings: OnceLock<Weak<crate::settings::SettingsStore>>,
}
impl Slots {
    pub(crate) fn new(quality:crate::settings::NcmPlaybackQuality)->Self{
        Self{external_queues:Default::default(),rows:Default::default(),analysis_files:Default::default(),attached:Default::default(),active_open:Default::default(),electron_slots:Default::default(),legacy_quality:RwLock::new(super::ncm_quality_str(quality)),settings:OnceLock::new()}
    }
    pub(crate) fn attach_settings(&self, store: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(store));
    }
    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }
    pub(crate) fn set_legacy_quality(&self,q:crate::settings::NcmPlaybackQuality){*self.legacy_quality.write()=super::ncm_quality_str(q);}
    // Transport commands are serialized. The synchronous input callback can run on
    // another thread, and an unrelated preload must not replace this open's error.
    pub(crate) fn with_open_error(
        &self,
        source: &str,
        open: impl FnOnce() -> tae::TaeResult<()>,
    ) -> CoreResult<()> {
        if !source.starts_with(PREFIX) {
            return Ok(open()?);
        }
        *self.active_open.lock() = Some((source.into(), None));
        let result = open();
        let failure = self.active_open.lock().take().and_then(|(_, error)| error);
        result.map_err(|err| failure.map(CoreError::Conflict).unwrap_or_else(|| err.into()))
    }
    pub(crate) fn legacy_failure(&self,entry:&QueueEntryView)->Option<CoreError>{
        let locale = self.resolved_locale();
        let raw=entry.snapshot_json.as_deref()?;
        match legacy_search::inspect(entry,raw,""){
            legacy_search::Legacy::NotApplicable if self.original_source(entry).is_some()=>Some(CoreError::Conflict(crate::i18n::pick(locale, "原版队列中的音源录音未能加载，请检查该音源登录与权限后重试", "Provider recording in the legacy queue failed to load; please check login and permissions and retry").into())),
            legacy_search::Legacy::NotApplicable | legacy_search::Legacy::Known(_) => None,
            legacy_search::Legacy::Incomplete=>Some(CoreError::Conflict(crate::i18n::pick(locale, "旧队列中缺少可核实的录音标识，请从音源重新选择这首歌", "Legacy queue is missing a verifiable recording ID; please re-select this song from the provider").into())),
        }
    }
    pub(crate) fn bind(&self, win: &QueuePlaybackWindow) {
        self.bind_next(win, win.next.as_ref());
    }
    pub(crate) fn bind_next(&self, win: &QueuePlaybackWindow, next: Option<&QueueEntryView>) {
        let mut rows=Vec::with_capacity(2);let mut originals=Vec::new();let q=*self.legacy_quality.read();
        for e in win.current.iter().chain(next){
            let Some(raw)=e.snapshot_json.as_deref()else{continue};
            let rec=if let Some(record)=raw.contains("\"nativeProviderAudio\"").then(||Record::read(raw)).flatten(){Some(record)}
                else{match legacy_search::inspect(e,raw,q){
                    legacy_search::Legacy::Known(r)=>Some(r),
                    legacy_search::Legacy::NotApplicable if matches!(win.queue.source_kind.as_str(),"legacy"|"electron-active")=>{
                        match legacy_search::electron(e,raw,q){
                            legacy_search::Legacy::Known(r)=>{originals.push((e.entry_id.clone(),e.track_id.clone()));Some(r)}
                            legacy_search::Legacy::Incomplete=>{originals.push((e.entry_id.clone(),e.track_id.clone()));None}
                            legacy_search::Legacy::NotApplicable=>None
                        }
                    }
                    _=>None
                }};
            if let Some(r)=rec{rows.push((e.entry_id.clone(),r));}
        }
        *self.electron_slots.write()=originals;
        let mut bound = self.rows.write();
        self.analysis_files.write().retain(|(id, _)| rows.iter().any(|(key, _)| key == id));
        *bound = rows;
    }
    // Only files actually opened by the decoder may stand in for a queue URI in
    // the analysis pool. Native selection still checks the URI and file stamp.
    fn record_open(&self, source: &str, path: Option<&std::path::Path>) {
        let Some(id) = source.strip_prefix(PREFIX) else { return };
        let rows = self.rows.read();
        if !rows.iter().any(|(key, _)| key == id) { return }
        let mut files = self.analysis_files.write();
        files.retain(|(key, _)| key != id);
        if let Some(path) = path {
            files.push((id.to_owned(), path.to_owned()));
        }
    }
    pub(crate) fn analysis_source(&self, source: &str) -> String {
        source.strip_prefix(PREFIX)
            .and_then(|id| self.analysis_files.read().iter()
                .find(|(key, _)| key == id)
                .map(|(_, path)| path.to_string_lossy().into_owned()))
            .unwrap_or_else(|| source.to_owned())
    }
    pub(crate) fn original_source(&self,e:&QueueEntryView)->Option<String>{
        self.electron_slots.read().iter().any(|(occ,tid)|occ==&e.entry_id && tid==&e.track_id).then(||format!("{PREFIX}{}",e.entry_id))
    }
    pub(crate) fn register_external_queue(&self,owner:&str,db:&twilight_db::TwilightDb,id:Option<&str>){let mut q=self.external_queues.write();if let Some(id)=id{q.insert(owner.into(),(db.clone(),id.into()));}else{q.remove(owner);}}
    fn find(&self, source: &str) -> Option<Record> {
        let id = source.strip_prefix(PREFIX)?;
        let current=self.rows
            .read()
            .iter()
            .find(|(k, _)| k == id)
            .map(|x| x.1.clone());
        if current.is_some(){return current}
        // Explicit session ownership allows independent decoders to resolve only their
        // registered durable queues, without replacing the main player's current slots.
        let queues=self.external_queues.read().values().cloned().collect::<Vec<_>>();
        for(db,queue)in queues{let raw=db.read(|c|{use rusqlite::OptionalExtension;Ok(c.query_row("SELECT payload_json FROM queue_snapshots WHERE queue_id=?1 AND entry_id=?2",rusqlite::params![queue,id],|r|r.get::<_,String>(0)).optional()?)}).ok().flatten();if let Some(r)=raw.as_deref().and_then(Record::read){return Some(r)}}None
    }
}
#[cfg(test)]mod session_tests{
    use super::*;
    #[test]fn independent_queue_bindings_survive_main_window_rebind_and_revoke(){
        let dir=tempfile::tempdir().unwrap();let db=twilight_db::TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
        let item=queue_item(&serde_json::json!({"id":"provider-a","title":"A"}),"qa","plugin.qa","high").unwrap();
        let q=twilight_db::queue::create_library_queue(&db,None,&[item],twilight_db::queue::QueueOrder::Original,None,Some(0),"zone",None).unwrap();
        let entry=twilight_db::queue::read_queue_page(&db,&q.id,0,1).unwrap().items.remove(0);let uri=source(&entry).unwrap();let slots=Slots::new(crate::settings::NcmPlaybackQuality::default());
        assert!(slots.find(&uri).is_none());slots.register_external_queue("zone:a",&db,Some(&q.id));assert_eq!(slots.find(&uri).unwrap().binding.provider_id,"qa");
        let other=twilight_db::queue::create_library_queue(&db,None,&[],twilight_db::queue::QueueOrder::Original,None,None,"main",None).unwrap();slots.bind(&twilight_db::queue::get_queue_playback_window(&db,&other.id).unwrap());assert!(slots.find(&uri).is_some());
        slots.register_external_queue("zone:a",&db,None);assert!(slots.find(&uri).is_none());
    }
}
#[derive(Clone)]
enum Bytes {
    Remote(Arc<Remote>),
    File(PathBuf),
}
struct Prepared {
    token: String,
    context: String,
    bytes: Bytes,
    expires: i64,
    refresh_at: i64,
}
pub(super) struct Host {
    pm: Arc<PluginManager>,
    root: PathBuf,
    slots: Arc<Slots>,
    io: Arc<IoRuntimeGuard>,
    recent: Mutex<VecDeque<Prepared>>,
    settings: OnceLock<Weak<crate::settings::SettingsStore>>,
    diagnostics: OnceLock<PathBuf>,
}
impl Host {
    pub(super) fn new(
        pm: Arc<PluginManager>,
        root: PathBuf,
        slots: Arc<Slots>,
        io: Arc<IoRuntimeGuard>,
    ) -> Self {
        Self {
            pm,
            root,
            slots,
            io,
            recent: Default::default(),
            settings: OnceLock::new(),
            diagnostics: OnceLock::new(),
        }
    }
    pub(super) fn attach_settings(&self, store: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(store));
    }
    /// Retain failed provider reads in the audio recovery log shown by diagnostics exports.
    pub(super) fn attach_diagnostics(&self, recovery_log: PathBuf) {
        let _ = self.diagnostics.set(recovery_log);
    }
    fn media_failure(
        &self,
        registration: &twilight_plugins::TwilightMediaProviderRegistration,
        refreshed: bool,
        error: std::io::Error,
        locale: crate::i18n::AppLocale,
    ) -> CoreError {
        let status = media_http_status(&error);
        if let Some(path) = self.diagnostics.get() {
            crate::audio_diagnostics::record_recovery(
                path,
                "provider.audio.failed",
                serde_json::json!({
                    "phase": "failed",
                    "provider": registration.id,
                    "plugin": registration.plugin_id,
                    "httpStatus": status,
                    "refreshed": refreshed,
                    "error": error.to_string(),
                }),
            );
        }
        let Some(status) = status else {
            return error.into();
        };
        let name = Some(registration.name.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or(&registration.id);
        CoreError::Conflict(match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "{name}音频服务器返回 HTTP {status}，暂时无法读取这首歌。请稍后重试；如果开启了代理或加速器，可在「设置 › 连接 › 网络代理」把代理模式改为关闭后再试"
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "{name} audio server returned HTTP {status}, so this song cannot be read right now. Retry later; if a proxy or network accelerator is running, set Settings › Connections › Network proxy mode to Off and try again"
            ),
        })
    }
    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(self.slots.resolved_locale())
    }
    async fn resolve(&self, r: &Record, claim: bool) -> CoreResult<Bytes> {
        let locale = self.resolved_locale();
        let now = super::now_epoch_ms();
        let b = &r.binding;
        if b.from_history && matches!(b.provider_id.as_str(),"local"|"network"|"podcast"|"radio"){
            return Err(CoreError::NotFound(crate::i18n::pick(locale, "此历史来源已不可用，请重新选择可用的录音", "This history source is no longer available; please select an available recording again").into()));
        }
        let (registration, context) = self
            .pm
            .browse_identity(&b.provider_id)
            .await?
            .filter(|(p, _)| {
                (b.from_history || p.plugin_id == b.plugin_id)
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
            .ok_or_else(|| CoreError::Conflict(crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into()))?;
        let policy = self.settings.get().and_then(Weak::upgrade)
            .filter(|_| registration.plugin_id == INTERNAL_NCM_PLUGIN_ID)
            .map_or(RecordingCache::Provider, |store| {
                let s = store.shared_snapshot();
                if s.cache_policy.streaming_audio == crate::settings::StreamingAudioCachePolicy::Off {
                    RecordingCache::Off
                } else if s.auto_mix_mode != tae::types::AutoMixMode::Off {
                    RecordingCache::PrepareAutoMix
                } else {
                    RecordingCache::Provider
                }
            });
        let mut cached_media = None;
        let mut refresh = {
            let cache = self.recent.lock().await;
            let prepared = cache.iter().find(|p| p.token == b.token && p.context == context);
            if let Some(p) = prepared.filter(|p| p.refresh_at > now) {
                match &p.bytes {
                    // The managed cache can be cleared while a paused item is still primed.
                    Bytes::File(path) if policy == RecordingCache::Off || !path.is_file() => {}
                    Bytes::Remote(remote) if remote.failed.load(Ordering::Acquire) => {}
                    Bytes::Remote(remote) if claim && !remote.claim_reader() => {
                        cached_media = Some(RecordingSource::Remote {
                            media: remote.media.clone(),
                            expires_at: Some(p.expires),
                        });
                    }
                    _ => return Ok(p.bytes.clone()),
                }
            }
            prepared.is_some() && cached_media.is_none()
        };
        let (bytes, expires) = loop {
            // Keep a healthy grant, not the previous decoder's page cache.
            let reopening = cached_media.is_some();
            let result = match cached_media.take() {
                Some(media) => media,
                None => self.pm.resolve_recording_with_cache(
                    &registration.plugin_id, &b.provider_id, &r.dto, &b.quality, refresh, policy,
                ).await?,
            };
            match result {
                RecordingSource::Remote { media, expires_at } => {
                    let expires = expires_at.unwrap_or_else(|| super::now_epoch_ms() + 480_000);
                    if expires <= super::now_epoch_ms() {
                        if !refresh {
                            refresh = true;
                            continue;
                        }
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "音频播放授权已过期",
                                "Audio playback authorization expired",
                            )
                            .into(),
                        ));
                    }
                    let reader = match media.open().await {
                        Ok(reader) => reader,
                        Err(_) if reopening => {
                            refresh = true;
                            continue;
                        }
                        // A signed URL can be rejected before its advertised expiry,
                        // including on the very first range of a restored occurrence.
                        Err(error) if !refresh
                            && registration.plugin_id == INTERNAL_NCM_PLUGIN_ID
                            && matches!(media_http_status(&error), Some(401 | 403 | 404 | 408 | 410 | 500 | 502 | 503 | 504)) =>
                        {
                            refresh = true;
                            continue;
                        }
                        Err(error) => return Err(self.media_failure(&registration, refresh, error, locale)),
                    };
                    let ncm_context = (registration.plugin_id == INTERNAL_NCM_PLUGIN_ID)
                        .then(|| context.clone());
                    let remote = Remote::new(media, reader, ncm_context, claim);
                    break (Bytes::Remote(Arc::new(remote)), expires);
                }
                RecordingSource::ManagedCache(path) => {
                    let (path, root) = (
                        std::fs::canonicalize(path)?,
                        std::fs::canonicalize(&self.root)?,
                    );
                    if !path.starts_with(root) || !path.is_file() {
                        return Err(CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "音频不在已授权的音源缓存中",
                            "Audio is not in an authorized provider cache",
                        )));
                    }
                    break (Bytes::File(path), i64::MAX);
                }
            }
        };
        if !self
            .pm
            .browse_identity(&b.provider_id)
            .await?
            .is_some_and(|(p, s)| {
                s == context
                    && p.plugin_id == registration.plugin_id
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "音源或账号已变化", "Provider or account changed")
                    .into(),
            ));
        }
        let mut cache = self.recent.lock().await;
        cache.retain(|p| p.token != b.token && p.expires > now);
        while cache.len() >= 4 {
            cache.pop_front();
        }
        cache.push_back(Prepared {
            token: b.token.clone(),
            context,
            bytes: bytes.clone(),
            refresh_at: expires - 120_000.min((expires - super::now_epoch_ms()).max(0) / 2),
            expires,
        });
        Ok(bytes)
    }
    fn open_failed(&self, source: &str, provider: Option<&str>, stage: &str, message: String) {
        if let Some((active, error)) = self.slots.active_open.lock().as_mut()
            && active == source
        {
            *error = Some(message);
        }
        if let Some(path) = self.diagnostics.get() {
            // No raw plugin exceptions, file paths or signed URLs in diagnostics.
            crate::audio_diagnostics::record_recovery(path, "provider.audio.open", serde_json::json!({
                "phase": "failed", "provider": provider, "stage": stage,
            }));
        }
    }

    pub(super) fn open(self: &Arc<Self>, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        let locale = self.resolved_locale();
        let Some(record) = self.slots.find(source) else {
            self.open_failed(source, None, "binding", crate::i18n::pick(
                locale, "队列中的音源信息已失效，请重新选择这首歌", "The queue binding is no longer available. Select the song again.",
            ).into());
            return None;
        };
        let record = Arc::new(record);
        let host = self.clone();
        let provider = record.binding.provider_id.as_str();
        let lookup = record.clone();
        let bytes = match self.io.run_blocking(async move { host.resolve(&lookup, true).await }) {
            Some(Ok(bytes)) => bytes,
            Some(Err(CoreError::Conflict(message))) => {
                self.open_failed(source, Some(provider), "resolve", message);
                return None;
            }
            failure => {
                let reason = failure.and_then(Result::err).map(|e| e.to_string().to_ascii_lowercase()).unwrap_or_default();
                let (stage, hint) = if reason.contains("登录") || reason.contains("login") || reason.contains("sign in") {
                    ("login", crate::i18n::pick(locale, "请登录该音源后重试", "Please sign in to this provider and retry"))
                } else if ["授权", "权限", "auth", "permission", "expired"].iter().any(|s| reason.contains(s)) {
                    ("authorization", crate::i18n::pick(locale, "请检查音源授权后重试", "Please check provider authorization and retry"))
                } else {
                    ("resolve", crate::i18n::pick(locale, "请检查音源是否启用、账号权限和网络，然后重试", "Please check that the provider is enabled, account permissions, and network, then retry"))
                };
                self.open_failed(source, Some(provider), stage, format!("{provider}: {hint}"));
                return None;
            }
        };
        match bytes {
            Bytes::File(p) => match LocalFileSeekableStream::open(p) {
                Ok(stream) => {
                    self.slots.record_open(source, stream.local_path());
                    Some(Box::new(stream))
                }
                Err(_) => {
                    self.open_failed(source, Some(provider), "cache", crate::i18n::pick(
                        locale, "无法读取缓存的音频文件，请检查缓存目录后重试", "Cannot read the cached song. Check the cache directory and retry.",
                    ).into());
                    None
                }
            },
            Bytes::Remote(reader) => {
                self.slots.record_open(source, None);
                Some(Box::new(Stream {
                    reader,
                    host: self.clone(),
                    record,
                    stop: watch::channel(false).0,
                }))
            }
        }
    }
    pub(super) async fn prime(&self, item: &QueueInsertItem) -> CoreResult<()> {
        let r = item
            .snapshot_json
            .as_deref()
            .and_then(Record::read)
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    self.resolved_locale(),
                    "无效的音源队列条目",
                    "Invalid provider queue entry",
                ))
            })?;
        self.resolve(&r, false).await?;
        Ok(())
    }
}
struct Stream {
    reader: Arc<Remote>,
    host: Arc<Host>,
    record: Arc<Record>,
    stop: watch::Sender<bool>,
}
impl SeekableInputStream for Stream {
    fn size(&self) -> i64 {
        self.reader.len as i64
    }
    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if dst.is_empty() {
            return 0;
        }
        let mut stop = self.stop.subscribe();
        let reader = self.reader.clone();
        let host = self.host.clone();
        let record = self.record.clone();
        let len = dst.len();
        let data = self.host.io.run_blocking(async move {
            let mut buf = vec![0; len];
            let n = tokio::select! {
                biased;
                _ = stop.wait_for(|s| *s) => return None,
                result = reader.read(&host, &record, offset, &mut buf) => match result {
                    Some(n) => n,
                    None => return Some(Err(reader.read_error())),
                },
            };
            buf.truncate(n);
            Some(Ok(buf))
        }).flatten();
        let data = match data {
            Some(Ok(buf)) => buf,
            Some(Err(code)) => return code,
            None => return -1,
        };
        dst[..data.len()].copy_from_slice(&data);
        data.len() as i32
    }
    fn cancel(&self) {
        self.stop.send_replace(true);
    }
}
