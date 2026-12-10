//! Provider download manager & service (`CoreDownloadsService` + `ProviderDownloadManager`),
//! porting `src/core/downloads/{service.ts, providerDownloadManager.ts, completedDownloadResult.ts}`.

#[path="download_postprocess.rs"]
mod postprocess;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

use uuid::Uuid;

use twilight_db::queue::QueueInsertItem;


use twilight_plugins::proxy::SafeFetchOptions;
use twilight_plugins::{PluginManager, ProxyAwareHttpClient};

use crate::app_core::AppCore;
use crate::error::{CoreError, CoreResult};
use crate::playback::PlaybackCoordinatorState;

fn utc_now_rfc3339() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

const POLL_INTERVAL: Duration = Duration::from_millis(1_500);
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const TERMINAL_TASK_RETENTION: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderDownloadQuality {
    Aac,
    Lossless,
    HiRes,
}

impl ProviderDownloadQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Lossless => "lossless",
            Self::HiRes => "hi-res",
        }
    }

    pub fn label(self) -> &'static str {
        self.label_for(crate::i18n::AppLocale::ZhCn)
    }

    pub fn label_for(self, locale: crate::i18n::AppLocale) -> &'static str {
        match self {
            Self::Aac => crate::i18n::pick(locale, "AAC / 标准", "AAC / Standard"),
            Self::Lossless => crate::i18n::pick(locale, "无损 (Lossless)", "Lossless"),
            Self::HiRes => crate::i18n::pick(locale, "Hi-Res 高解析", "Hi-Res"),
        }
    }

    pub fn parse(raw: &str) -> CoreResult<Self> {
        Self::parse_for(raw, crate::i18n::AppLocale::ZhCn)
    }

    pub fn parse_for(raw: &str, locale: crate::i18n::AppLocale) -> CoreResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "aac" => Ok(Self::Aac),
            "lossless" => Ok(Self::Lossless),
            "hi-res" | "hires" => Ok(Self::HiRes),
            other => Err(CoreError::InvalidArgument(match locale {
                crate::i18n::AppLocale::ZhCn => format!("下载音质无效：{other}"),
                crate::i18n::AppLocale::EnUs => format!("Invalid download quality: {other}"),
            })),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderDownloadStatus {
    Queued,
    Preparing,
    Downloading,
    Completed,
    Failed,
    Cancelled,
}

impl ProviderDownloadStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Preparing => "preparing",
            Self::Downloading => "downloading",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn label(self) -> &'static str {
        self.label_for(crate::i18n::AppLocale::ZhCn)
    }

    pub fn label_for(self, locale: crate::i18n::AppLocale) -> &'static str {
        match self {
            Self::Queued => crate::i18n::pick(locale, "排队中", "Queued"),
            Self::Preparing => crate::i18n::pick(locale, "准备中", "Preparing"),
            Self::Downloading => crate::i18n::pick(locale, "下载中", "Downloading"),
            Self::Completed => crate::i18n::pick(locale, "已完成", "Completed"),
            Self::Failed => crate::i18n::pick(locale, "失败", "Failed"),
            Self::Cancelled => crate::i18n::pick(locale, "已取消", "Cancelled"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDownloadTrackInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreDownloadTask {
    pub id: String,
    pub provider_id: String,
    pub provider_job_id: String,
    pub track: ProviderDownloadTrackInfo,
    #[serde(skip)]
    pub raw_track: Value,
    pub requested_quality: ProviderDownloadQuality,
    pub actual_quality: Option<ProviderDownloadQuality>,
    pub quality_verified: bool,
    pub status: ProviderDownloadStatus,
    pub progress: f64,
    pub queue_position: Option<u64>,
    pub target_path: Option<PathBuf>,
    pub file_size: Option<u64>,
    #[serde(default)]
    pub added_to_library: bool,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteDownloadTask {
    job_id: String,
    status: String,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    queue_position: Option<u64>,
    #[serde(default)]
    actual_quality: Option<String>,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    file_size: Option<u64>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteDownloadFile {
    url: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    file_size: Option<u64>,
    #[serde(default)]
    actual_quality: Option<String>,
}

struct TaskEntry {
    task: CoreDownloadTask,
    committing: bool,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

pub struct CoreDownloadsService {
    app: Arc<AppCore>,
    plugin_manager: Arc<PluginManager>,
    http: ProxyAwareHttpClient,
    artwork: Option<Arc<super::ArtworkBroker>>,
    revision: AtomicU64,
    tasks: RwLock<Vec<TaskEntry>>,
    // Completed results grant the one canonical audio file for this host session only.
    completed_audio: RwLock<std::collections::HashSet<PathBuf>>,
    result_lock: AsyncMutex<()>,
    stopped: AtomicBool,
}

impl CoreDownloadsService {
    pub fn new(
        app: Arc<AppCore>,
        plugin_manager: Arc<PluginManager>,
        http: ProxyAwareHttpClient,
    ) -> Arc<Self> {
        Self::with_artwork(app, plugin_manager, http, None)
    }
    pub(super) fn with_artwork(app:Arc<AppCore>,plugin_manager:Arc<PluginManager>,http:ProxyAwareHttpClient,artwork:Option<Arc<super::ArtworkBroker>>) -> Arc<Self> {
        Arc::new(Self {
            app,
            plugin_manager,
            http,
            artwork,
            revision: AtomicU64::new(0),
            tasks: RwLock::new(Vec::new()),
            completed_audio:Default::default(),
            result_lock: AsyncMutex::new(()),
            stopped: AtomicBool::new(false),
        })
    }

    pub(crate) fn grants_completed_path(&self,path:&Path)->bool{self.completed_audio.read().contains(path)}
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn counts(&self) -> (usize, usize) {
        let tasks = self.tasks.read();
        let total = tasks.len();
        let active = tasks
            .iter()
            .filter(|e| !e.task.status.is_terminal())
            .count();
        (total, active)
    }

    pub fn list(&self) -> Vec<CoreDownloadTask> {
        let mut items: Vec<_> = self
            .tasks
            .read()
            .iter()
            .map(|e| e.task.clone())
            .collect();
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        items
    }

    pub fn get(&self, task_id: &str) -> CoreResult<CoreDownloadTask> {
        self.tasks
            .read()
            .iter()
            .find(|e| e.task.id == task_id)
            .map(|e| e.task.clone())
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "下载任务不存在",
                        "Download task not found",
                    )
                    .into(),
                )
            })
    }

    pub async fn create(
        self: &Arc<Self>,
        provider_id: String,
        track: Value,
        quality: ProviderDownloadQuality,
        target_root: Option<PathBuf>,
    ) -> CoreResult<CoreDownloadTask> {
        let locale = self.app.resolved_locale();
        if self.stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "下载服务已关闭", "Download service is shut down")
                    .into(),
            ));
        }
        let pid = normalize_provider_id_for(&provider_id, locale)?;
        let (track_info, normalized_track) = normalize_track_for(&track, locale)?;
        let root = self.resolve_target_root(target_root)?;

        let providers = self.plugin_manager.list_registered_providers().await;
        let reg = providers
            .into_iter()
            .find(|p| {
                p.id == pid
                    && p.supported_methods.iter().any(|m| m == "createDownload")
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("音源 `{pid}` 不支持下载或不可用"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Provider `{pid}` does not support downloads or is unavailable")
                    }
                })
            })?;

        let idempotency = Uuid::new_v4().to_string();
        let raw_remote = self
            .plugin_manager
            .invoke_provider(
                &reg.plugin_id,
                &reg.id,
                "createDownload",
                &[json!({
                    "track": normalized_track,
                    "quality": quality.as_str(),
                })],
                Some(&idempotency),
            )
            .await?;

        let remote: RemoteDownloadTask = serde_json::from_value(raw_remote).map_err(|e| {
            CoreError::InvalidArgument(match locale {
                crate::i18n::AppLocale::ZhCn => format!("Provider 下载任务响应无效：{e}"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Invalid provider download task response: {e}")
                }
            })
        })?;
        let status = match remote.status.as_str() {
            "ready" => ProviderDownloadStatus::Preparing,
            "failed" => ProviderDownloadStatus::Failed,
            "queued" | "preparing" => ProviderDownloadStatus::Queued,
            "cancelled" => ProviderDownloadStatus::Cancelled,
            _ => {
                return Err(CoreError::InvalidArgument(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("Provider 下载任务状态无效：{}", remote.status)
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Invalid provider download task status: {}", remote.status)
                    }
                }));
            }
        };
        let actual_quality = remote
            .actual_quality
            .as_deref()
            .and_then(|q| ProviderDownloadQuality::parse(q).ok());
        let now = utc_now_rfc3339();
        let task = CoreDownloadTask {
            id: Uuid::new_v4().to_string(),
            provider_id: pid,
            provider_job_id: remote.job_id.trim().to_string(),
            track: track_info,
            raw_track: normalized_track,
            requested_quality: quality,
            actual_quality,
            quality_verified: false,
            status,
            progress: clamp_progress(remote.progress),
            queue_position: remote.queue_position,
            target_path: None,
            file_size: remote.file_size,
            added_to_library: false,
            error: remote.error.map(|e| e.chars().take(1000).collect()),
            warning: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let task_id = task.id.clone();
        let handle = if !task.status.is_terminal() {
            let svc = Arc::clone(self);
            let plugin_id = reg.plugin_id.clone();
            let remote_file_name = remote.file_name.clone();
            let remote_ready = remote.status == "ready";
            let cancel_bg = Arc::clone(&cancel);
            let tid = task_id.clone();
            Some(tokio::spawn(async move {
                svc.run_task(
                    tid,
                    plugin_id,
                    root,
                    remote_ready,
                    remote_file_name,
                    cancel_bg,
                )
                .await;
            }))
        } else {
            None
        };

        {
            let mut guard = self.tasks.write();
            guard.push(TaskEntry {
                committing:false,
                task: task.clone(),
                cancel,
                handle,
            });
            prune_terminal_tasks(&mut guard);
        }
        self.bump_revision();
        Ok(task)
    }

    pub async fn cancel(&self, task_id: &str) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        let (provider_id, job_id, cancel_flag, handle) = {
            let mut guard = self.tasks.write();
            let entry = guard
                .iter_mut()
                .find(|e| e.task.id == task_id)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "下载任务不存在", "Download task not found")
                            .into(),
                    )
                })?;
            if entry.task.status.is_terminal() || entry.committing {
                return Ok(());
            }
            entry.cancel.store(true, Ordering::Release);
            (
                entry.task.provider_id.clone(),
                entry.task.provider_job_id.clone(),
                Arc::clone(&entry.cancel),
                entry.handle.take(),
            )
        };

        let providers = self.plugin_manager.list_registered_providers().await;
        if let Some(reg) = providers.into_iter().find(|p| p.id == provider_id) {
            let _ = self
                .plugin_manager
                .invoke_provider(&reg.plugin_id, &reg.id, "cancelDownload", &[json!(job_id)], None)
                .await;
        }
        if let Some(h) = handle {
            let _ = h.await;
        }
        if cancel_flag.load(Ordering::Acquire) {
            self.patch_task(task_id, |t| {
                if !t.status.is_terminal() {
                    t.status = ProviderDownloadStatus::Cancelled;
                    t.error = None;
                }
            });
        }
        Ok(())
    }

    pub async fn retry(self: &Arc<Self>, task_id: &str) -> CoreResult<CoreDownloadTask> {
        let prev = self.get(task_id)?;
        if !matches!(
            prev.status,
            ProviderDownloadStatus::Failed | ProviderDownloadStatus::Cancelled
        ) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "只有失败或已取消的任务可以重试",
                    "Only failed or cancelled tasks can be retried",
                )
                .into(),
            ));
        }
        self.create(
            prev.provider_id,
            prev.raw_track,
            prev.requested_quality,
            None,
        )
        .await
    }

    pub async fn is_indexed(&self, task_id: &str) -> CoreResult<bool> {
        let task = self.get(task_id)?;
        let Some(path) = task.target_path else {
            return Ok(false);
        };
        if !path.is_file() {
            return Ok(false);
        }
        let path_str = path.to_string_lossy().into_owned();
        let db = self.app.db().clone();
        let found = tokio::task::spawn_blocking(move || -> CoreResult<bool> {
            let norm = path_str.replace('\\', "/");
            let count: i64 = db.read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM tracks WHERE file_path = ?1 OR replace(file_path, '\\', '/') = ?2",
                    rusqlite::params![path_str, norm],
                    |r| r.get(0),
                )?)
            })?;
            Ok(count > 0)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        Ok(found)
    }

    pub async fn add_to_library(&self, task_id: &str) -> CoreResult<PathBuf> {
        let locale = self.app.resolved_locale();
        let _guard = self.result_lock.lock().await;
        let task = self.get(task_id)?;
        if task.status != ProviderDownloadStatus::Completed {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "下载尚未完成", "Download is not complete yet").into(),
            ));
        }
        let source = task.target_path.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(locale, "下载文件路径缺失", "Download file path is missing")
                    .into(),
            )
        })?;
        if !source.is_file() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "下载文件不存在，可能已被移动",
                    "Downloaded file does not exist; it may have been moved",
                )
                .into(),
            ));
        }
        let settings = self.app.settings().snapshot();
        let first_lib = settings
            .library_folders
            .first()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "请先在设置中添加音乐库目录",
                        "Please add a music library folder in Settings first",
                    )
                    .into(),
                )
            })?;
        let lib_root = PathBuf::from(first_lib);
        let in_lib = settings.library_folders.iter().any(|root| {
            let r = Path::new(root);
            source.starts_with(r)
        });
        let target = if in_lib {
            self.patch_task(task_id, |t| t.added_to_library = true);
            source
        } else {
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("track");
            let ext = source
                .extension()
                .and_then(|s| s.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            let dest = lib_root.join(format!("{stem}-{}{ext}", task.id));
            tokio::fs::create_dir_all(&lib_root).await?;
            tokio::fs::copy(&source, &dest).await?;
            self.patch_task(task_id, |t| {
                t.target_path = Some(dest.clone());
                t.added_to_library = true;
            });
            dest
        };
        let _ = self
            .app
            .scan_service()
            .scan_configured(crate::scanner::ScanMode::Incremental);
        Ok(target)
    }

    pub async fn play_downloaded(&self, task_id: &str) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let task = self.get(task_id)?;
        if task.status != ProviderDownloadStatus::Completed {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "下载尚未完成", "Download is not complete yet").into(),
            ));
        }
        let path = task.target_path.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(locale, "下载文件路径缺失", "Download file path is missing")
                    .into(),
            )
        })?;
        if !path.is_file() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "下载文件不存在", "Downloaded file does not exist")
                    .into(),
            ));
        }
        let file_str = path.to_string_lossy().into_owned();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("download")
            .to_string();
        let snap = json!({
            "id": format!("download:{}", task.id),
            "source": "local",
            "title": task.track.title,
            "artist": task.track.artist,
            "album": task.track.album.clone().unwrap_or_default(),
            "filePath": file_str,
            "fileName": file_name,
            "duration": 0.0,
            "size": task.file_size.unwrap_or(0),
            "cover": task.track.cover,
        });
        let item = QueueInsertItem {
            track_id: format!("download:{}", task.id),
            snapshot_json: Some(snap.to_string()),
        };
        self.app.playback().enqueue_items(&[item], true)
    }

    pub fn reveal_path(&self, task_id: &str) -> CoreResult<PathBuf> {
        let locale = self.app.resolved_locale();
        let task = self.get(task_id)?;
        if task.status != ProviderDownloadStatus::Completed {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "下载尚未完成", "Download is not complete yet").into(),
            ));
        }
        let path = task.target_path.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(locale, "下载文件路径缺失", "Download file path is missing")
                    .into(),
            )
        })?;
        if !path.exists() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "下载文件不存在", "Downloaded file does not exist")
                    .into(),
            ));
        }
        Ok(path)
    }

    pub async fn shutdown(&self) {
        self.stopped.store(true, Ordering::Release);
        let handles: Vec<JoinHandle<()>> = {
            let mut guard = self.tasks.write();
            guard
                .iter_mut()
                .filter_map(|e| {
                    if !e.committing {e.cancel.store(true, Ordering::Release);}
                    e.handle.take()
                })
                .collect()
        };
        for h in handles {
            let _ = h.await;
        }
    }

    async fn run_task(
        self: Arc<Self>,
        task_id: String,
        plugin_id: String,
        target_root: PathBuf,
        initially_ready: bool,
        initial_file_name: Option<String>,
        cancel: Arc<AtomicBool>,
    ) {
        let res = self
            .run_task_inner(
                &task_id,
                &plugin_id,
                &target_root,
                initially_ready,
                initial_file_name,
                &cancel,
            )
            .await;
        if let Err(err) = res {
            let cancelled = cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire);
            self.patch_task(&task_id, |t| {
                if t.status != ProviderDownloadStatus::Cancelled {
                    if cancelled {
                        t.status = ProviderDownloadStatus::Cancelled;
                        t.error = None;
                    } else {
                        t.status = ProviderDownloadStatus::Failed;
                        t.error = Some(err.to_string());
                    }
                }
            });
        }
    }

    async fn run_task_inner(
        &self,
        task_id: &str,
        plugin_id: &str,
        target_root: &Path,
        initially_ready: bool,
        mut remote_file_name: Option<String>,
        cancel: &AtomicBool,
    ) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        let mut ready = initially_ready;
        let task = self.get(task_id)?;
        let provider_id = task.provider_id.clone();
        let job_id = task.provider_job_id.clone();

        while !ready {
            if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "已取消", "Cancelled").into(),
                ));
            }
            tokio::time::sleep(POLL_INTERVAL).await;
            if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "已取消", "Cancelled").into(),
                ));
            }
            let raw = self
                .plugin_manager
                .invoke_provider(plugin_id, &provider_id, "getDownloadStatus", &[json!(job_id)], None)
                .await?;
            let remote: RemoteDownloadTask = serde_json::from_value(raw).map_err(|e| {
                CoreError::InvalidArgument(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("下载状态解析失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to parse download status: {e}"),
                })
            })?;
            remote_file_name = remote.file_name.or(remote_file_name);
            match remote.status.as_str() {
                "ready" => ready = true,
                "failed" | "expired" => {
                    return Err(CoreError::Conflict(remote.error.unwrap_or_else(|| {
                        if remote.status == "expired" {
                            crate::i18n::pick(
                                locale,
                                "远端下载任务已过期",
                                "Remote download task expired",
                            )
                            .into()
                        } else {
                            crate::i18n::pick(
                                locale,
                                "远端下载任务失败",
                                "Remote download task failed",
                            )
                            .into()
                        }
                    })));
                }
                "cancelled" => {
                    self.patch_task(task_id, |t| {
                        t.status = ProviderDownloadStatus::Cancelled;
                        t.error = None;
                    });
                    return Ok(());
                }
                other => {
                    let st = if other == "queued" {
                        ProviderDownloadStatus::Queued
                    } else {
                        ProviderDownloadStatus::Preparing
                    };
                    let aq = remote
                        .actual_quality
                        .as_deref()
                        .and_then(|q| ProviderDownloadQuality::parse(q).ok());
                    self.patch_task(task_id, |t| {
                        t.status = st;
                        t.progress = clamp_progress(remote.progress) * 0.45;
                        t.queue_position = remote.queue_position;
                        if aq.is_some() {
                            t.actual_quality = aq;
                        }
                    });
                }
            }
        }

        tokio::fs::create_dir_all(target_root).await?;
        let raw_file = self
            .plugin_manager
            .invoke_provider(plugin_id, &provider_id, "getDownloadFile", &[json!(job_id)], None)
            .await?;
        let file: RemoteDownloadFile = serde_json::from_value(raw_file).map_err(|e| {
            CoreError::InvalidArgument(match locale {
                crate::i18n::AppLocale::ZhCn => format!("下载文件响应无效：{e}"),
                crate::i18n::AppLocale::EnUs => format!("Invalid download file response: {e}"),
            })
        })?;
        let parsed_url = url::Url::parse(file.url.trim()).map_err(|e| {
            CoreError::InvalidArgument(match locale {
                crate::i18n::AppLocale::ZhCn => format!("下载 URL 无效：{e}"),
                crate::i18n::AppLocale::EnUs => format!("Invalid download URL: {e}"),
            })
        })?;
        let is_loopback = parsed_url.scheme() == "http"
            && matches!(
                parsed_url.host_str(),
                Some("127.0.0.1" | "localhost" | "[::1]")
            );
        if !is_loopback {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    locale,
                    "Provider 下载文件必须通过 127.0.0.1 回环代理交付",
                    "Provider download file must be delivered via 127.0.0.1 loopback proxy",
                )
                .into(),
            ));
        }

        let preferences = self.app.settings().snapshot().download_preferences;
        let target_path = available_target_path_for(
            target_root,
            file.file_name.as_deref().or(remote_file_name.as_deref()),
            &task.track,
            preferences.naming,
            locale,
        )
        .await?;
        let (part_file, part_path) = tempfile::Builder::new().prefix(".twilight-download-").suffix(".part").tempfile_in(target_root)?.into_parts();
        let aq = file
            .actual_quality
            .as_deref()
            .and_then(|q| ProviderDownloadQuality::parse(q).ok());
        self.patch_task(task_id, |t| {
            t.status = ProviderDownloadStatus::Downloading;
            t.progress = 0.45;
            t.queue_position = None;
            t.target_path = Some(target_path.clone());
            if aq.is_some() {
                t.actual_quality = aq;
            }
            if file.file_size.is_some() {
                t.file_size = file.file_size;
            }
        });

        let is_loopback_http = parsed_url.scheme() == "http";
        let mut resp = self
            .http
            .open_safe_stream(
                parsed_url.as_str(),
                SafeFetchOptions {
                    allow_loopback_http: is_loopback_http,
                    max_bytes: usize::MAX,
                    max_redirects: 5,
                },
            )
            .await
            .map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("下载文件请求失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Download file request failed: {e}"),
                })
            })?;
        let declared_size = resp.content_length();
        let expected_size = file.file_size.or(declared_size);
        if expected_size.is_some_and(|s| s > MAX_DOWNLOAD_BYTES) {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    locale,
                    "下载文件超过 4 GiB 限制",
                    "Download file exceeds 4 GiB limit",
                )
                .into(),
            ));
        }

        let write_result: CoreResult<u64> = async {
            let mut f = tokio::fs::File::from_std(part_file);
            let mut received = 0u64;
            let mut last_pct = 0.45f64;
            while let Some(chunk) = resp.chunk().await.map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("读取下载流失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to read download stream: {e}"),
                })
            })? {
                if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "已取消", "Cancelled").into(),
                    ));
                }
                received = received.saturating_add(chunk.len() as u64);
                if received > MAX_DOWNLOAD_BYTES {
                    return Err(CoreError::InvalidArgument(
                        crate::i18n::pick(
                            locale,
                            "下载文件超过 4 GiB 限制",
                            "Download file exceeds 4 GiB limit",
                        )
                        .into(),
                    ));
                }
                f.write_all(&chunk).await?;
                if let Some(exp) = expected_size.filter(|&s| s > 0) {
                    let next_pct = 0.45 + ((received as f64 / exp as f64) * 0.54).min(0.54);
                    if next_pct - last_pct >= 0.02 {
                        last_pct = next_pct;
                        self.patch_task(task_id, |t| t.progress = next_pct);
                    }
                }
            }
            f.flush().await?;
            f.sync_all().await?;
            Ok(received)
        }
        .await;

        let received = write_result?;
        if let Some(exp) = expected_size
            && received != exp
        {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("下载文件大小不匹配：预期 {exp} 字节，实际 {received} 字节")
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("Download file size mismatch: expected {exp} bytes, got {received} bytes")
                }
            }));
        }
        let mut warnings = Vec::new();
        let mut lyrics = Vec::new();
        if preferences.embed_metadata || preferences.save_lyrics {
            match self
                .plugin_manager
                .invoke_provider(
                    plugin_id,
                    &provider_id,
                    "getLyrics",
                    &[task.raw_track],
                    None,
                )
                .await
            {
                Ok(value) => {
                    lyrics = postprocess::lyric_files(&value);
                    if preferences.save_lyrics && lyrics.is_empty() {
                        warnings.push(
                            crate::i18n::pick(
                                locale,
                                "音源未提供可保存的歌词",
                                "Provider did not provide savable lyrics",
                            )
                            .into(),
                        )
                    }
                }
                Err(_) => warnings.push(
                    crate::i18n::pick(
                        locale,
                        "歌词获取失败，音频已保留",
                        "Failed to fetch lyrics; audio file preserved",
                    )
                    .into(),
                ),
            }
        }
        if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "已取消", "Cancelled").into(),
            ));
        }
        let cover = if preferences.embed_metadata
            && let Some(handle) = task
                .track
                .cover
                .as_deref()
                .filter(|s| s.starts_with("twilight-media://image/"))
            && let Some(art) = &self.artwork
        {
            art.download_image(handle).await
        } else {
            None
        };
        let target = target_path.clone();
        let embed = preferences.embed_metadata;
        let text = postprocess::embedded_lyrics(&lyrics).map(str::to_owned);
        let (stage, verified, metadata_warnings) = tokio::task::spawn_blocking(move || {
            postprocess::prepare(
                part_path,
                &target,
                &task.track,
                embed,
                cover,
                text.as_deref(),
                locale,
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        warnings.extend(metadata_warnings);
        // Atomically enter the publish phase against cancel(): once it starts, the
        // completed result wins. No sidecars or grants exist before publication.
        {
            let mut tasks = self.tasks.write();
            let entry = tasks
                .iter_mut()
                .find(|e| e.task.id == task_id)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "下载任务不存在", "Download task not found")
                            .into(),
                    )
                })?;
            if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "已取消", "Cancelled").into(),
                ));
            }
            entry.committing = true;
        }
        let final_size = std::fs::metadata(&stage)?.len();
        stage
            .persist_noclobber(&target_path)
            .map_err(|e| CoreError::Io(e.error))?;
        if preferences.save_lyrics
            && let Some(warning) = postprocess::save_sidecars(&target_path, &lyrics, locale).await
        {
            warnings.push(warning)
        }
        let settings = self.app.settings().snapshot();
        let in_library = settings
            .library_folders
            .iter()
            .any(|root| target_path.starts_with(Path::new(root)));
        if in_library {
            let _ = self
                .app
                .scan_service()
                .scan_configured(crate::scanner::ScanMode::Incremental);
        }

        self.patch_task(task_id, |t| {
            if let Some(vq) = verified {
                t.actual_quality = Some(vq);
                t.quality_verified = true;
            }
            if !warnings.is_empty() {
                t.warning = Some(warnings.join("；"));
            }
            if t.status==ProviderDownloadStatus::Cancelled{return}
            if let Ok(path)=std::fs::canonicalize(&target_path) && path.is_file() && crate::scanner::is_supported_audio_path(&path) {
                self.completed_audio.write().insert(path);
            }
            t.status = ProviderDownloadStatus::Completed;
            t.progress = 1.0;
            t.file_size = Some(final_size);
            t.target_path = Some(target_path);
            t.added_to_library = in_library;
            t.error = None;
        });

        Ok(())
    }

    fn resolve_target_root(&self, requested: Option<PathBuf>) -> CoreResult<PathBuf> {
        if let Some(req) = requested {
            if req.is_absolute() {
                return Ok(req);
            }
        }
        let settings = self.app.settings().snapshot();
        if !settings.download_folder.trim().is_empty() {
            return Ok(PathBuf::from(settings.download_folder));
        }
        if let Some(first) = settings
            .library_folders
            .iter()
            .find(|s| !s.trim().is_empty())
        {
            return Ok(PathBuf::from(first));
        }
        Ok(self.app.paths().data_dir.join("downloads"))
    }

    fn patch_task(&self, task_id: &str, f: impl FnOnce(&mut CoreDownloadTask)) {
        let mut guard = self.tasks.write();
        if let Some(entry) = guard.iter_mut().find(|e| e.task.id == task_id) {
            f(&mut entry.task);
            entry.task.updated_at = utc_now_rfc3339();
        }
        prune_terminal_tasks(&mut guard);
        drop(guard);
        self.bump_revision();
    }

    fn bump_revision(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }
}

fn prune_terminal_tasks(guard: &mut Vec<TaskEntry>) {
    let terminal_count = guard.iter().filter(|e| e.task.status.is_terminal()).count();
    if terminal_count <= TERMINAL_TASK_RETENTION {
        return;
    }
    let mut to_remove = terminal_count - TERMINAL_TASK_RETENTION;
    guard.retain(|e| {
        if to_remove > 0 && e.task.status.is_terminal() && e.handle.is_none() {
            to_remove -= 1;
            false
        } else {
            true
        }
    });
}

fn normalize_provider_id_for(raw: &str, locale: crate::i18n::AppLocale) -> CoreResult<String> {
    let id = raw.trim().to_ascii_lowercase();
    let valid = !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | ':' | '-'));
    if !valid {
        return Err(CoreError::InvalidArgument(
            crate::i18n::pick(locale, "Provider ID 无效", "Invalid Provider ID").into(),
        ));
    }
    Ok(id)
}

#[allow(dead_code)]
fn normalize_track(raw: &Value) -> CoreResult<(ProviderDownloadTrackInfo, Value)> {
    normalize_track_for(raw, crate::i18n::AppLocale::ZhCn)
}

fn normalize_track_for(
    raw: &Value,
    locale: crate::i18n::AppLocale,
) -> CoreResult<(ProviderDownloadTrackInfo, Value)> {
    let Some(obj) = raw.as_object() else {
        return Err(CoreError::InvalidArgument(
            crate::i18n::pick(locale, "下载曲目信息无效", "Invalid download track metadata")
                .into(),
        ));
    };
    let id = match obj.get("id") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(locale, "下载曲目缺少 id", "Download track is missing id")
                    .into(),
            ));
        }
    };
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CoreError::InvalidArgument(
                crate::i18n::pick(locale, "下载曲目缺少标题", "Download track is missing title")
                    .into(),
            )
        })?
        .chars()
        .take(300)
        .collect::<String>();
    let artist = obj
        .get("artist")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::i18n::pick(locale, "未知艺人", "Unknown Artist"))
        .chars()
        .take(300)
        .collect::<String>();
    let album = obj
        .get("album")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(300).collect());
    let cover = [obj.get("cover"),obj.get("coverUrl")].into_iter().flatten().filter_map(Value::as_str)
        .find(|s|s.starts_with("twilight-media://image/"))
        .or_else(||obj.get("coverUrl").or_else(||obj.get("cover")).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let mut normalized = raw.clone();
    if let Some(m) = normalized.as_object_mut() {
        m.insert("id".into(), Value::String(id.clone()));
        m.insert("title".into(), Value::String(title.clone()));
        m.insert("artist".into(), Value::String(artist.clone()));
    }
    Ok((
        ProviderDownloadTrackInfo {
            id,
            title,
            artist,
            album,
            cover,
        },
        normalized,
    ))
}

fn clamp_progress(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn infer_quality_from_metadata(meta: &twilight_media::tags::AudioMetadata) -> Option<ProviderDownloadQuality> {
    let fmt = meta.format.as_deref()?.to_ascii_uppercase();
    let lossless = matches!(
        fmt.as_str(),
        "FLAC" | "ALAC" | "WAV" | "PCM" | "WAVE-FLOAT" | "AIFF" | "APE" | "WAVPACK" | "DSF" | "DFF"
    );
    if lossless {
        if meta.sample_rate.unwrap_or(44_100) > 48_000 {
            Some(ProviderDownloadQuality::HiRes)
        } else {
            Some(ProviderDownloadQuality::Lossless)
        }
    } else if fmt.contains("AAC") {
        Some(ProviderDownloadQuality::Aac)
    } else {
        None
    }
}

async fn available_target_path_for(
    root: &Path,
    remote_file_name: Option<&str>,
    track: &ProviderDownloadTrackInfo,
    naming: crate::settings::DownloadNamingMode,
    locale: crate::i18n::AppLocale,
) -> CoreResult<PathBuf> {
    let remote_base = remote_file_name
        .and_then(|n| Path::new(n).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let ext = Path::new(remote_base)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .filter(|e| {
            matches!(
                e.as_str(),
                ".mp3"
                    | ".flac"
                    | ".wav"
                    | ".wave"
                    | ".aac"
                    | ".ogg"
                    | ".wma"
                    | ".m4a"
                    | ".mp4"
                    | ".aiff"
                    | ".aif"
                    | ".opus"
                    | ".alac"
                    | ".ape"
                    | ".webm"
                    | ".mqa"
                    | ".wv"
                    | ".dsf"
                    | ".dff"
            )
        })
        .unwrap_or_else(|| ".m4a".to_string());
    let suggested = naming
        .format_track_name(&track.artist, &track.title)
        .or_else(|| {
            Path::new(remote_base)
                .file_stem()?
                .to_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| format!("{} - {}", track.artist, track.title));
    let base_stem = sanitize_segment(&suggested);
    for idx in 0..10_000usize {
        let suffix = if idx == 0 {
            String::new()
        } else {
            format!(" ({idx})")
        };
        let candidate = root.join(format!("{base_stem}{suffix}{ext}"));
        if tokio::fs::try_exists(&candidate).await.unwrap_or(true) {
            continue;
        }
        return Ok(candidate);
    }
    Err(CoreError::Conflict(
        crate::i18n::pick(
            locale,
            "无法为下载文件分配不冲突的文件名",
            "Could not allocate a non-conflicting filename for download",
        )
        .into(),
    ))
}

fn sanitize_segment(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = s.trim_end_matches(['.', ' ']).trim();
    let clipped: String = trimmed.chars().take(180).collect();
    if clipped.is_empty() || clipped == "." || clipped == ".." {
        "Downloaded Track".into()
    } else {
        clipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_core::AppCorePaths;
    use tempfile::TempDir;

    #[test]
    fn download_quality_parsing_and_sanitization() {
        assert_eq!(
            ProviderDownloadQuality::parse("hi-res").unwrap(),
            ProviderDownloadQuality::HiRes
        );
        assert_eq!(
            ProviderDownloadQuality::parse("lossless").unwrap(),
            ProviderDownloadQuality::Lossless
        );
        assert_eq!(
            ProviderDownloadQuality::parse("aac").unwrap(),
            ProviderDownloadQuality::Aac
        );
        assert!(ProviderDownloadQuality::parse("flac").is_err());
        assert_eq!(sanitize_segment("Artist / Song: Test?"), "Artist _ Song_ Test_");
    }

    #[tokio::test]
    async fn resolve_target_root_prefers_download_folder_then_library_then_data_dir() {
        let tmp = TempDir::new().unwrap();
        let app = AppCore::bootstrap(AppCorePaths::isolated(tmp.path()), None, false).unwrap();
        let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
        let pm = Arc::new(PluginManager::new(
            twilight_plugins::PluginManagerConfig {
                plugins_dir: tmp.path().join("plugins"),
                bundled_plugins_dir: None,
                state_file: tmp.path().join("plugin-states.json"),
                data_root: tmp.path().join("plugin-data"),
                host_version: "0.0.0-test".into(),
                allow_loopback_http: true,
                idle_hibernate_ms: 0,
                official_ncm_login_available: false,
            },
            http.clone(),
            twilight_plugins::PureRustNcmGateway::new(http.clone(), Default::default()),
            None,
        ));
        let svc = CoreDownloadsService::new(app.clone(), pm, http);
        assert_eq!(
            svc.resolve_target_root(None).unwrap(),
            app.paths().data_dir.join("downloads")
        );
        let dl_dir = tmp.path().join("my-downloads");
        app.update_settings(|s| s.download_folder = dl_dir.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(svc.resolve_target_root(None).unwrap(), dl_dir);
    }
}

#[cfg(test)]
#[path="cast_download_grants_test.rs"]
mod cast_download_grants_test;
