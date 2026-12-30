//! Lifetime owner for the external-playlist picker, previews, matching and durable source changes.
#[path="manual_documents.rs"] mod documents;
#[path="manual_matching.rs"] mod matching;
use crate::{PlaybackOrderMode, SongSearchRequest, TwilightRuntime};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::OnceCell;
use twilight_db::external_import as db;
use twilight_plugins::metadata_realm::{MetadataPort, PortableRealm};
type Result<T> = std::result::Result<T, String>;
fn save_playlist_document(dest: &std::path::Path, contents: &str, locale: crate::i18n::AppLocale) -> Result<()> {
    let dir = dest.parent().filter(|p| !p.as_os_str().is_empty()).ok_or_else(|| {
        crate::i18n::pick(locale, "无效的保存位置", "Invalid save location").to_string()
    })?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    use std::io::Write as _;
    temp.write_all(contents.as_bytes()).map_err(|e| e.to_string())?;
    temp.flush().map_err(|e| e.to_string())?;
    temp.persist(dest).map_err(|e| e.to_string())?;
    Ok(())
}

fn export_track(row: twilight_db::manual_documents::ExportTrackRow) -> twilight_media::playlists::PlaylistExportTrack {
    twilight_media::playlists::PlaylistExportTrack {
        title: row.title,
        artist: row.artist,
        album: row.album,
        duration_sec: row.duration_sec,
        file_path: row.file_path,
        source: row.source,
    }
}
struct Stop(Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
type Grants = Arc<Mutex<HashMap<String, PathBuf>>>;
struct Ticket(String, Grants);
impl Drop for Ticket {
    fn drop(&mut self) {
        self.1.lock().unwrap().remove(&self.0);
    }
}
struct Live {
    program: Arc<PortableRealm>,
    io: tokio::runtime::Handle,
}
impl Drop for Live {
    fn drop(&mut self) {
        let p = self.program.clone();
        self.io.spawn(async move { p.shutdown().await });
    }
}
pub struct ExternalImports {
    runtime: Weak<TwilightRuntime>,
    grants: Grants,
    live: OnceCell<Live>,
    choices: Mutex<HashMap<String, Value>>,
    metadata_cooldowns: Mutex<HashMap<String, std::time::Instant>>,
}
impl ExternalImports {
    pub fn new(rt: &Arc<TwilightRuntime>) -> Arc<Self> {
        Arc::new(Self {
            runtime: Arc::downgrade(rt),
            grants: Default::default(),
            live: OnceCell::new(),
            choices: Default::default(),
            metadata_cooldowns: Default::default(),
        })
    }
    fn locale(&self) -> crate::i18n::AppLocale {
        self.runtime
            .upgrade()
            .map(|r| r.app().resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }
    pub fn runtime(&self) -> Result<Arc<TwilightRuntime>> {
        self.runtime.upgrade().ok_or_else(|| "播放器已关闭".into())
    }
    /// Sleep without holding the app alive; never start a JS realm for an unused empty library.
    pub async fn follow(service: Weak<Self>) {
        let mut observed = None;
        loop {
            {
                let Some(s) = service.upgrade() else { return };
                let Ok(r) = s.runtime() else { return };
                let epoch = r.plugin_manager().provider_epoch();
                let last = observed.replace(epoch);
                if last != Some(epoch) {
                    let live = s.live.get().is_some();
                    let needed = if live {
                        true
                    } else {
                        tokio::task::spawn_blocking(move || {
                            (if last.is_none() {
                                db::pending_ids(r.app().db())
                            } else {
                                db::imported_ids(r.app().db())
                            })
                            .is_ok_and(|v| v.as_array().is_some_and(|v| !v.is_empty()))
                        })
                        .await
                        .unwrap_or(false)
                    };
                    if needed {
                        let _ = if last.is_none() {
                            s.program().await.map(|_| ())
                        } else {
                            s.act("provider-change", Value::Null).await.map(|_| ())
                        };
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }
    async fn program(&self) -> Result<&Live> {
        self.live
            .get_or_try_init(|| async {
                let r = self.runtime()?;
                let weak = self.runtime.clone();
                let grants = self.grants.clone();
                let port: MetadataPort = Arc::new(move |op, q| {
                    let w = weak.clone();
                    let grants = grants.clone();
                    Box::pin(async move {
                        let r = w.upgrade().ok_or("播放器已关闭")?;
                        host(r, &op, q, grants).await
                    })
                });
                let p = Arc::new(
                    PortableRealm::start_import(r.ncm_gateway().http_client().clone(), port)
                        .await
                        .map_err(|e| e.to_string())?,
                );
                if let Err(e) = p.act("boot", Value::Null).await {
                    p.shutdown().await;
                    return Err(e.to_string());
                }
                Ok(Live {
                    program: p,
                    io: tokio::runtime::Handle::current(),
                })
            })
            .await
    }
    /// Only the desktop OS picker supplies paths to this capability. A JS read resolves and
    /// consumes one host-issued token; plugins cannot enumerate or reuse picker selections.
    pub async fn selected_file(&self, path: PathBuf) -> Result<Value> {
        let key = uuid::Uuid::new_v4().to_string();
        let _ticket = Ticket(key.clone(), self.grants.clone());
        self.grants.lock().unwrap().insert(key.clone(), path);
        self.act("file", json!({"key":key})).await
    }
    pub async fn act(&self, op: &str, mut q: Value) -> Result<Value> {
        if op == "bind" {
            let locale = self.locale();
            q.as_object_mut()
                .ok_or_else(|| crate::i18n::pick(locale, "无效的绑定", "Invalid binding"))?
                .remove("track");
            let key = q.get("choice").and_then(Value::as_str);
            q["track"] = match key {
                Some(id) => self
                    .choices
                    .lock()
                    .unwrap()
                    .get(id)
                    .cloned()
                    .ok_or_else(|| {
                        crate::i18n::pick(
                            locale,
                            "选源结果已过期，请再次搜索",
                            "Source choice expired; please search again",
                        )
                    })?,
                None => Value::Null,
            };
        }
        let program = &self.program().await?.program;
        if op == "link" && q.is_object() {
            q["epoch"] = self.runtime()?.plugin_manager().provider_epoch().into();
        }
        let mut result = program.act(op, q).await.map_err(|e| {
            e.to_string()
                .trim_start_matches("JS runtime error: ")
                .to_owned()
        })?;
        if op == "status" && let Some(plugin) = result["plugin"].as_str()
            .or_else(|| result["preview"]["plugin"].as_str()) {
            let queued = self.runtime()?.plugin_manager().playlist_import_queued(plugin).await;
            result["queued"] = queued.into();
        }
        Ok(result)
    }
    pub async fn candidates(&self, query: &str, cancel: Arc<AtomicBool>) -> Result<Value> {
        self.candidate_page(query, 50, None, cancel).await
    }
    pub async fn source_candidates(
        &self,
        query: &str,
        current: &str,
        cancel: Arc<AtomicBool>,
    ) -> Result<Value> {
        self.candidate_page(query, 40, Some(current), cancel).await
    }
    async fn candidate_page(
        &self,
        query: &str,
        limit: usize,
        current: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<Value> {
        let r = self.runtime()?;
        let page = r
            .search_songs(
                SongSearchRequest {
                    query: query.to_owned(),
                    limit,
                    offset: 0,
                    local_only: false,
                },
                cancel.clone(),
            )
            .await
            .map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Acquire) {
            return Err(crate::i18n::pick(self.locale(), "搜索已取消", "Search cancelled").into());
        }
        let mut choices = self.choices.lock().unwrap();
        choices.clear();
        Ok(page.items.into_iter().filter(|v|current.is_none_or(|x|v.track["id"]!=x)).map(|v|{
            let key=uuid::Uuid::new_v4().to_string();let t=v.track;let dto=json!({"choice":key,"title":t["title"],"artist":t["artist"],"album":t["album"],"duration":t["duration"],"source":v.source_name});
            choices.insert(key,t);dto
        }).collect::<Vec<_>>().into())
    }
    pub async fn replace_choice(&self, rev: i64, old: &str, key: &str) -> Result<usize> {
        let locale = self.locale();
        let original = self
            .choices
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or_else(|| {
                crate::i18n::pick(
                    locale,
                    "选源结果已过期，请重新搜索",
                    "Source choice expired; please search again",
                )
            })?;
        let rt = self.runtime()?;
        let next = self.act("track-snapshot", original).await?;
        let old = old.to_owned();
        tokio::task::spawn_blocking(move || {
            twilight_db::manual_members::replace_reference(rt.app().db(), rev, &old, &next)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }
    pub async fn play(
        &self,
        id: String,
        entry: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        let r = self.runtime()?;
        let r2 = r.clone();
        let all = entry.is_none();
        let (view, i) =
            tokio::task::spawn_blocking(move || db::playable(r2.app().db(), &id, entry.as_deref()))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
        let mode = match r.app().playback().play_mode() {
            PlaybackOrderMode::Heart => PlaybackOrderMode::Sequential,
            mode => mode,
        };
        let start = if all && mode == PlaybackOrderMode::Shuffle {
            uuid::Uuid::new_v4().as_u128() as usize % view.entry_ids.len()
        } else { i };
        r.play_saved_playlist(Arc::new(view), start, mode, cancel)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    /// Pure-Rust 5-format playlist exporter (`m3u`, `m3u8`, `pls`, `xspf`, `csv`) supporting
    /// `manual`, `imported`, and `aggregate` playlists with atomic temp-file replacement.
    pub async fn export_playlist(
        &self,
        id: String,
        fmt: String,
        dest: PathBuf,
        relative_paths: bool,
    ) -> Result<String> {
        let locale = self.locale();
        let format = twilight_media::playlists::PlaylistExportFormat::from_str_lossy(&fmt)
            .ok_or_else(|| match locale {
                crate::i18n::AppLocale::ZhCn => format!("不支持此导出格式: {fmt}"),
                crate::i18n::AppLocale::EnUs => format!("Unsupported export format: {fmt}"),
            })?;
        let r = self.runtime()?;
        tokio::task::spawn_blocking(move || -> Result<String> {
            let (playlist_name, rows) =
                twilight_db::manual_documents::export_playlist_rows(r.app().db(), &id)
                    .map_err(|e| e.to_string())?;
            let tracks: Vec<_> = rows.into_iter().map(export_track).collect();
            let written_count = match format {
                twilight_media::playlists::PlaylistExportFormat::M3u
                | twilight_media::playlists::PlaylistExportFormat::M3u8
                | twilight_media::playlists::PlaylistExportFormat::Pls => tracks
                    .iter()
                    .filter(|t| {
                        !t.file_path
                            .trim_matches(|c: char| c.is_whitespace() || c == '\0')
                            .is_empty()
                    })
                    .count(),
                twilight_media::playlists::PlaylistExportFormat::Xspf
                | twilight_media::playlists::PlaylistExportFormat::Csv => tracks.len(),
            };
            let options = twilight_media::playlists::PlaylistExportOptions {
                playlist_name,
                relative_to: relative_paths
                    .then(|| dest.parent().map(std::path::Path::to_path_buf))
                    .flatten(),
                include_utf8_bom: format == twilight_media::playlists::PlaylistExportFormat::Csv,
            };
            let content = twilight_media::playlists::export_playlist(format, &tracks, &options)?;
            save_playlist_document(&dest, &content, locale)?;
            let ext_upper = format.extension().to_uppercase();
            Ok(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("已导出 {ext_upper} 歌单（{written_count} 首）")
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("Exported {ext_upper} playlist ({written_count} tracks)")
                }
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }
    pub async fn export_manual_playlist_document(
        &self,
        id: String,
        name: String,
        format: twilight_media::playlists::PlaylistExportFormat,
        dest: PathBuf,
    ) -> Result<String> {
        let r = self.runtime()?;
        let locale = self.locale();
        tokio::task::spawn_blocking(move || {
            let rows = twilight_db::manual_documents::manual_playlist_document_rows(r.app().db(), &id, &name)
                .map_err(|e| e.to_string())?;
            let tracks = rows.into_iter().map(export_track).collect::<Vec<_>>();
            let contents = twilight_media::playlists::export_manual_playlist_document(format, &tracks)?;
            save_playlist_document(&dest, &contents, locale)?;
            let format = format.extension().to_uppercase();
            Ok(match locale {
                crate::i18n::AppLocale::ZhCn => format!("已导出 {format} 歌单"),
                crate::i18n::AppLocale::EnUs => format!("Exported {format} playlist"),
            })
        }).await.map_err(|e| e.to_string())?
    }
    /// Pure-Rust multi-format manual playlist file import (`m3u`, `m3u8`, `pls`, `xspf`, `wpl`,
    /// `asx`, `kgl`, Apple XML `plist`, `csv`, `tsv`, `txt`) without starting a JS realm.
    pub async fn import_playlist_file_native(
        &self,
        id: String,
        name: String,
        path: PathBuf,
    ) -> Result<String> {
        let r = self.runtime()?;
        let locale = r.app().resolved_locale();
        tokio::task::spawn_blocking(move || -> Result<String> {
            use std::io::Read as _;
            let max = twilight_media::playlists::EXTERNAL_PLAYLIST_MAX_BYTES as u64;
            let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            let meta = file.metadata().map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > max {
                return Err(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("不是普通文件或超过 {} MiB 上限", max / (1 << 20))
                    }
                    crate::i18n::AppLocale::EnUs => format!(
                        "Not a regular file or exceeds {} MiB limit",
                        max / (1 << 20)
                    ),
                });
            }
            let mut data = Vec::with_capacity(meta.len() as usize);
            file.take(meta.len() + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() as u64 != meta.len() {
                return Err(
                    crate::i18n::pick(
                        locale,
                        "所选文件已变化，请重新选择",
                        "Selected file changed; please choose again",
                    )
                    .into(),
                );
            }

            let file_str = path.to_string_lossy().to_string();
            let parsed = twilight_media::playlists::parse_external_playlist_bytes(
                &data,
                &file_str,
                Some(path.as_path()),
            )
            .map_err(|e| e.to_string())?;

            let entries: Vec<Value> = parsed
                .songs
                .into_iter()
                .map(|song| {
                    let loc = song.locations.into_iter().next().unwrap_or_default();
                    json!({
                        "path": loc,
                        "title": song.title,
                        "artist": song.artist,
                        "album": song.album,
                        "duration": song.duration,
                    })
                })
                .collect();
            let dto = json!({
                "name": parsed.name,
                "entries": entries,
            });
            let (added, missing) =
                twilight_db::manual_documents::import_document(r.app().db(), &id, &name, &dto)
                    .map_err(|e| e.to_string())?;
            Ok(match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "已导入 {added} 首{}",
                    if missing > 0 {
                        format!("，{missing} 首未匹配")
                    } else {
                        String::new()
                    }
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "Imported {added} track(s){}",
                    if missing > 0 {
                        format!(", {missing} unmatched")
                    } else {
                        String::new()
                    }
                ),
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }
    pub async fn list_repairable_playlists(
        &self,
    ) -> Result<Vec<crate::maintenance::RepairablePlaylistSummary>> {
        let r = self.runtime()?;
        tokio::task::spawn_blocking(move || crate::maintenance::list_repairable_playlists(r.app()))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }
    pub async fn preview_repair_folder(
        &self,
        playlist_id: String,
        folder: PathBuf,
    ) -> Result<crate::maintenance::PlaylistRepairPlan> {
        let r = self.runtime()?;
        tokio::task::spawn_blocking(move || {
            crate::maintenance::preview_playlist_repair_folder(r.app(), &playlist_id, &folder)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }
    pub async fn commit_repair_folder(
        &self,
        plan: crate::maintenance::PlaylistRepairPlan,
    ) -> Result<String> {
        let r = self.runtime()?;
        let unresolved = plan.unresolved.len();
        let ambiguous = plan.ambiguous.len();
        let repaired = tokio::task::spawn_blocking(move || {
            crate::maintenance::commit_playlist_repair_plan(r.app(), &plan)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        Ok(match self.locale() {
            crate::i18n::AppLocale::ZhCn => {
                format!("已修复 {repaired} 首，未解决 {unresolved} 首，存在歧义 {ambiguous} 首")
            }
            crate::i18n::AppLocale::EnUs => {
                format!("Repaired {repaired}, unresolved {unresolved}, ambiguous {ambiguous}")
            }
        })
    }
}
async fn host(r: Arc<TwilightRuntime>, op: &str, q: Value, grants: Grants) -> Result<Value> {
    let locale = r.app().resolved_locale();
    let flag = Arc::new(AtomicBool::new(false));
    let _guard = Stop(flag.clone());
    match op {
        "file" => {
            let path = grants
                .lock()
                .unwrap()
                .remove(q["key"].as_str().unwrap_or(""))
                .ok_or_else(|| {
                    crate::i18n::pick(
                        locale,
                        "文件选择已失效，请重新选择",
                        "File selection expired; please choose again",
                    )
                })?;
            tokio::task::spawn_blocking(move || {
                twilight_plugins::playlist_file::read_selected(&path, flag)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
        }
        "http" => twilight_plugins::playlist_http::read(r.ncm_gateway().http_client(), &q).await,
        "sources" => {
            let (p, _) = r
                .collection_sources(flag)
                .await
                .map_err(|e| e.to_string())?;
            Ok(p.into_iter().map(|p|json!({"id":p.id,"pluginId":p.plugin_id,"name":p.name,"methods":p.supported_methods})).collect::<Vec<_>>().into())
        }
        "provider" => {
            let plugin = q["plugin"].as_str().ok_or_else(|| {
                crate::i18n::pick(locale, "缺少扩展标识", "Missing plugin identifier")
            })?;
            let id = q["provider"].as_str().ok_or_else(|| {
                crate::i18n::pick(locale, "缺少音源标识", "Missing provider identifier")
            })?;
            let method = q["method"].as_str().ok_or_else(|| {
                crate::i18n::pick(locale, "缺少音源能力", "Missing provider capability")
            })?;
            let args = q["args"].as_array().ok_or_else(|| {
                crate::i18n::pick(locale, "无效的页参数", "Invalid page arguments")
            })?;
            if !matches!(method, "readPlaylistImportPage" | "searchSongs")
                || args.len() != 3
                || !args[0].is_string()
                || !args[1].is_u64()
                || !args[2].is_u64()
            {
                return Err(
                    crate::i18n::pick(locale, "无效的读取能力", "Invalid read capability").into(),
                );
            }
            let registered = r
                .plugin_manager()
                .list_providers_in_registration_order()
                .await;
            if !registered.iter().any(|p| {
                p.id == id
                    && p.plugin_id == plugin
                    && p.supported_methods.iter().any(|m| m == method)
            }) {
                return Err(crate::i18n::pick(
                    locale,
                    "对应音源已停用或不支持此操作",
                    "The corresponding audio source is disabled or does not support this operation",
                )
                .into());
            }
            let mut v = r
                .plugin_manager()
                .invoke_metadata_provider(plugin, id, method, args)
                .await
                .map_err(|e| twilight_plugins::redact_sensitive_text(&e.to_string()))?;
            if method == "searchSongs"
                && let Some(rows) = v["items"].as_array_mut()
            {
                rows.retain(|t| {
                    t["id"].as_str().is_some_and(|s| !s.is_empty())
                        && t["source"].as_str().is_none_or(|src| src == id)
                });
                for t in rows {
                    if let Some(o) = t.as_object_mut() {
                        for field in [
                            "url",
                            "streamUrl",
                            "headers",
                            "cookie",
                            "nativeProviderAudio",
                        ] {
                            o.remove(field);
                        }
                        o.insert("source".into(), id.into());
                        o.insert("filePath".into(), o["id"].clone());
                    }
                }
            }
            Ok(v)
        }
        "local" | "paths" | "authorize" | "document" | "context" | "pendingIds" | "importedIds"
        | "commit" | "revision" | "detail" | "apply" => {
            let op = op.to_string();
            tokio::task::spawn_blocking(move || {
                let d = r.app().db();
                match op.as_str() {
                    "revision" => {
                        twilight_db::library::get_browse_revision(d, "playlists").map(Into::into)
                    }
                    "paths" => db::exact_paths(d, &q["paths"]),
                    "local" => db::local(d, &q),
                    "authorize" => db::authorize(d, &q).map(Into::into),
                    "pendingIds" => db::pending_ids(d),
                    "importedIds" => db::imported_ids(d),
                    "document" => db::document(d, q["id"].as_str().unwrap_or("")),
                    "context" => db::context(d, q["id"].as_str()),
                    "detail" => {
                        let mut v = db::detail(d, &q)?;
                        for e in v["rows"].as_array_mut().into_iter().flatten() {
                            let t = &mut e["resolution"]["track"];
                            if !t.is_object() {
                                continue;
                            }
                            let handle = t["cover"].as_str().and_then(|raw| {
                                if raw.starts_with("cover://") && t["source"] == "local"
                                    || raw.starts_with("data:image/")
                                    || raw.starts_with("twilight-media://image/native-")
                                {
                                    Some(raw.into())
                                } else {
                                    r.artwork().grant(raw)
                                }
                            });
                            t["cover"] = handle.into();
                        }
                        Ok(v)
                    }
                    "commit" => db::commit(d, &q),
                    "apply" => db::apply(d, &q).map(Into::into),
                    _ => unreachable!(),
                }
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
        }
        _ => Err(crate::i18n::pick(locale, "不支持的导入端口", "Unsupported import port").into()),
    }
}
