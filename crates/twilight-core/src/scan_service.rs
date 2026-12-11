//! Application-owned scan jobs. One worker serializes manual scans and watcher reconciliation.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, unbounded};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};

use crate::error::{CoreError, CoreResult};
use crate::scanner::{LibraryScanner, ScanMode, ScanObserver, ScanOptions, ScanProgress};
use crate::settings::SettingsStore;
use crate::watcher::{LibraryWatchChange, LibraryWatcherService, WatchChangeKind};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanJobState {
    #[default]
    Idle,
    Running,
    PauseRequested,
    Paused,
    Cancelling,
    Interrupting,
    Interrupted,
    Cancelled,
    Completed,
    Failed,
}

impl ScanJobState {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Running
                | Self::PauseRequested
                | Self::Paused
                | Self::Cancelling
                | Self::Interrupting
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanJobSnapshot {
    #[serde(default)]
    pub reset_epoch: i64,
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub mode: ScanMode,
    pub job_id: u64,
    pub state: ScanJobState,
    pub from_watcher: bool,
    /// A user-selected full import, not a routine watch or maintenance scan.
    #[serde(default)]
    pub explicit_import: bool,
    pub progress: ScanProgress,
    pub removed_tracks: usize,
    pub error: Option<String>,
}

struct JobControl {
    state: Mutex<ScanJobSnapshot>,
    wake: Condvar,
    changes: watch::Sender<ScanJobSnapshot>,
    journal_path: PathBuf,
    stopped: AtomicBool,
    resetting: AtomicBool,
    settings: Option<Arc<SettingsStore>>,
}

const JOURNAL_OPTIONS: JsonFileOptions<'static> = JsonFileOptions {
    label: "library-scan.json",
    max_bytes: 1024 * 1024,
};

impl JobControl {
    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .as_ref()
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    fn publish(&self, state: &ScanJobSnapshot) {
        self.changes.send_replace(state.clone());
    }

    fn persist(&self, state: &ScanJobSnapshot) -> CoreResult<()> {
        write_json_value_atomic(&self.journal_path, state, JOURNAL_OPTIONS, |_| true)?;
        Ok(())
    }

    fn begin(
        &self,
        options: ScanOptions,
        explicit_import: bool,
        scanner: &LibraryScanner,
        commands: &Sender<WorkerCommand>,
    ) -> CoreResult<u64> {
        let locale = self.resolved_locale();
        let mut state = self.state.lock();
        if self.stopped.load(Ordering::SeqCst) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped").into(),
            ));
        }
        if self.resetting.load(Ordering::SeqCst) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "媒体库正在重置", "Library is resetting").into(),
            ));
        }
        if state.state.is_active() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "已有扫描任务正在运行",
                    "A scan job is already running",
                )
                .into(),
            ));
        }
        let next = ScanJobSnapshot {
            roots: options.roots.clone(),
            mode: options.mode,
            explicit_import,
            reset_epoch: scanner.reset_epoch()?,
            job_id: state.job_id + 1,
            state: ScanJobState::Running,
            from_watcher: false,
            ..Default::default()
        };
        self.persist(&next)?;
        // Enqueue under the same lock as reset reservation; a Start must never
        // overtake a reset accepted after this job was created.
        commands
            .send(WorkerCommand::Start(options, explicit_import))
            .map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped").into(),
                )
            })?;
        *state = next;
        self.publish(&state);
        Ok(state.job_id)
    }
    /// Returns whether reconciliation completed, including control requests accepted
    /// during the final commit. The caller holds the lock until publication.
    fn finish_pass(
        &self,
        state: &mut parking_lot::MutexGuard<'_, ScanJobSnapshot>,
        summary: crate::scanner::ScanSummary,
    ) -> bool {
        // A request can arrive during the final SQLite commit. Honor it
        // under the terminal-state lock, preserving any committed tracks.
        let cancelled = summary.cancelled || !self.checkpoint_locked(state);
        state.state = if cancelled {
            if state.error.is_some() {
                ScanJobState::Failed
            } else if state.state == ScanJobState::Interrupting {
                ScanJobState::Interrupted
            } else {
                ScanJobState::Cancelled
            }
        } else {
            ScanJobState::Completed
        };
        state.removed_tracks = summary.tracks_removed;
        if state.error.is_none() {
            state.error = summary.errors.first().cloned();
        }
        !cancelled
    }

    fn checkpoint_locked(&self, state: &mut parking_lot::MutexGuard<'_, ScanJobSnapshot>) -> bool {
        if state.state == ScanJobState::PauseRequested {
            state.state = ScanJobState::Paused;
            if let Err(error) = self.persist(state) {
                state.error = Some(match self.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => format!("保存扫描状态失败：{error}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to save scan state: {error}"),
                });
                state.state = ScanJobState::Cancelling;
            }
            self.publish(state);
        }
        while state.state == ScanJobState::Paused {
            self.wake.wait(state);
        }
        !matches!(
            state.state,
            ScanJobState::Cancelling | ScanJobState::Interrupting
        )
    }
}

impl ScanObserver for JobControl {
    fn checkpoint(&self) -> bool {
        self.checkpoint_locked(&mut self.state.lock())
    }

    fn progress(&self, progress: ScanProgress) {
        let mut state = self.state.lock();
        let durable_boundary = state.progress.phase != progress.phase
            || state.progress.persisted_tracks != progress.persisted_tracks;
        state.progress = progress;
        if durable_boundary && let Err(error) = self.persist(&state) {
            state.error = Some(match self.resolved_locale() {
                crate::i18n::AppLocale::ZhCn => format!("保存扫描状态失败：{error}"),
                crate::i18n::AppLocale::EnUs => format!("Failed to save scan state: {error}"),
            });
            state.state = ScanJobState::Cancelling;
        }
        self.publish(&state);
    }
}

enum WorkerCommand {
    MaintainFiles(Box<dyn FnOnce() + Send>),
    Start(ScanOptions,bool),
    Reset(
        i64,
        Sender<CoreResult<twilight_db::library::LibraryResetResult>>,
    ),
    Shutdown,
}

/// Lives with Core, so closing a settings page does not cancel a job or stop folder monitoring.
pub struct LibraryScanService {
    control: Arc<JobControl>,
    commands: Sender<WorkerCommand>,
    worker: Mutex<Option<JoinHandle<()>>>,
    settings: Arc<SettingsStore>,
    cover_cache_dir: PathBuf,
    scanner: Arc<LibraryScanner>,
    watcher: Arc<LibraryWatcherService>,
}

impl LibraryScanService {
    pub fn start(
        scanner: Arc<LibraryScanner>,
        watcher: Arc<LibraryWatcherService>,
        settings: Arc<SettingsStore>,
        cover_cache_dir: PathBuf,
    ) -> CoreResult<Self> {
        // Ensure SQLite `library_exclusions` and JSON settings exclusions stay unified in the live watcher.
        let settings_exclusions = settings.snapshot().library_exclusions;
        let _ = watcher.sync_exclusions_from_db(scanner.db(), &settings_exclusions);

        let journal_path = settings.file_path().with_file_name("library-scan.json");
        let mut initial = match load_json_file_with_backup::<ScanJobSnapshot, _>(
            &journal_path,
            JOURNAL_OPTIONS,
            |_| true,
        ) {
            Ok(JsonFileLoadResult::Missing) => ScanJobSnapshot::default(),
            Ok(JsonFileLoadResult::Loaded(value) | JsonFileLoadResult::Recovered { value, .. }) => {
                value
            }
            Err(error) => ScanJobSnapshot {
                state: ScanJobState::Failed,
                error: Some(match settings.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("无法恢复上次扫描：{error}；可重新发起完整重扫")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Failed to restore previous scan: {error}; you can start a full rescan")
                    }
                }),
                ..Default::default()
            },
        };
        let reset_epoch = scanner.reset_epoch()?;
        if initial.reset_epoch != reset_epoch {
            // The DB transaction is authoritative even if a crash/write failure
            // prevented the JSON journal from recording the completed reset.
            initial = ScanJobSnapshot {
                job_id: initial.job_id,
                reset_epoch,
                state: ScanJobState::Cancelled,
                ..Default::default()
            };
        }
        if initial.state.is_active() {
            initial.state = if initial.state == ScanJobState::Cancelling {
                ScanJobState::Cancelled
            } else {
                ScanJobState::Interrupted
            };
        }
        let (changes, _) = watch::channel(initial.clone());
        let control = Arc::new(JobControl {
            state: Mutex::new(initial),
            wake: Condvar::new(),
            changes,
            journal_path,
            stopped: AtomicBool::new(false),
            resetting: AtomicBool::new(false),
            settings: Some(settings.clone()),
        });
        let (commands, receiver) = unbounded();
        let worker_control = control.clone();
        let worker_settings = settings.clone();
        let worker_covers = cover_cache_dir.clone();
        let worker_scanner = scanner.clone();
        let worker_watcher = watcher.clone();
        let worker = thread::Builder::new()
            .name("twilight-library-jobs".into())
            .spawn(move || {
                let scanner = worker_scanner;
                let watcher = worker_watcher;
                let mut next_poll = Instant::now() + Duration::from_secs(15);
                let mut poll_delay = Duration::from_secs(15);
                loop {
                    let mut polling = false;
                    let mut importing=false;
                    let mut watch_changes = Vec::new();
                    let options = match receiver.recv_timeout(Duration::from_millis(100)) {
                        Ok(WorkerCommand::Start(options,explicit)) => {importing=explicit;options},
                        Ok(WorkerCommand::MaintainFiles(work)) => {
                            scanner.maintain_files(work);
                            continue;
                        }
                        Ok(WorkerCommand::Reset(revision, completed)) => {
                            let result = scanner.reset_library(revision);
                            if let Ok(result) = &result {
                                watcher.discard_pending_changes();
                                let mut state = worker_control.state.lock();
                                *state = ScanJobSnapshot {
                                    job_id: state.job_id,
                                    reset_epoch: result.reset_epoch,
                                    state: ScanJobState::Cancelled,
                                    ..Default::default()
                                };
                                if let Err(error) = worker_control.persist(&state) {
                                    state.error = Some(match worker_settings.resolved_locale() {
                                        crate::i18n::AppLocale::ZhCn => {
                                            format!("媒体库已重置，但扫描状态保存失败：{error}")
                                        }
                                        crate::i18n::AppLocale::EnUs => {
                                            format!("Library was reset, but saving scan state failed: {error}")
                                        }
                                    });
                                }
                                worker_control.publish(&state);
                            }
                            worker_control.resetting.store(false, Ordering::SeqCst);
                            let _ = completed.send(result);
                            continue;
                        }
                        Ok(WorkerCommand::Shutdown)
                        | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                            // At most one bounded transaction between checks for foreground jobs,
                            // shutdown and watcher events. No DB polling after the cursor is done.
                            scanner.catalog_index.advance();
                            // Do not drain a pending manual job's events or lose changes during a scan.
                            let mut state = worker_control.state.lock();
                            if state.state.is_active()
                                || worker_control.resetting.load(Ordering::SeqCst)
                                || state.state == ScanJobState::Interrupted
                                || worker_control.stopped.load(Ordering::SeqCst)
                            {
                                continue;
                            }
                            let current = worker_settings.snapshot();
                            let mut roots = Vec::new();
                            for change in watcher.drain_settled_changes() {
                                if current.watch_library
                                    && current
                                        .library_folders
                                        .iter()
                                        .any(|r| std::path::Path::new(r) == change.root)
                                {
                                    if !roots.contains(&change.root) {
                                        roots.push(change.root.clone());
                                    }
                                    watch_changes.push(change);
                                }
                            }
                            if current.watch_library && Instant::now() >= next_poll {
                                let statuses = watcher.status();
                                for root in &current.library_folders {
                                    let root = PathBuf::from(root);
                                    if !statuses.iter().any(|s| s.root == root && s.active) {
                                        if !roots.contains(&root) {
                                            roots.push(root.clone());
                                        }
                                        watch_changes.push(LibraryWatchChange {
                                            path: root.clone(),
                                            root,
                                            kind: WatchChangeKind::Reconcile,
                                        });
                                        polling = true;
                                    }
                                }
                                next_poll = Instant::now() + poll_delay;
                            }
                            if roots.is_empty() {
                                continue;
                            }
                            *state = ScanJobSnapshot {
                                reset_epoch: state.reset_epoch,
                                roots: roots.clone(),
                                job_id: state.job_id + 1,
                                state: ScanJobState::Running,
                                from_watcher: true,
                                ..Default::default()
                            };
                            if let Err(error) = worker_control.persist(&state) {
                                state.state = ScanJobState::Failed;
                                state.error = Some(match worker_settings.resolved_locale() {
                                    crate::i18n::AppLocale::ZhCn => {
                                        format!("保存扫描任务失败：{error}")
                                    }
                                    crate::i18n::AppLocale::EnUs => {
                                        format!("Failed to save scan task: {error}")
                                    }
                                });
                                worker_control.publish(&state);
                                continue;
                            }
                            worker_control.publish(&state);
                            ScanOptions {
                                roots,
                                mode: ScanMode::Incremental,
                                cover_cache_dir: Some(worker_covers.clone()),
                                ..Default::default()
                            }
                        }
                    };
                    let result = (|| {
                        if importing {
                            twilight_db::music_preferences::exclusions::restore_import_roots(scanner.db(),&options.roots)?;
                            watcher.sync_exclusions_from_db(scanner.db(),&worker_settings.snapshot().library_exclusions)?;
                        }
                        if watch_changes.is_empty() {
                            scanner.scan_observed(&options, worker_control.as_ref())
                        } else {
                            scanner.scan_watched(&options, &watch_changes, worker_control.as_ref())
                        }
                    })();
                    if polling {
                        let changed = result
                            .as_ref()
                            .is_ok_and(|s| s.tracks_upserted > 0 || s.tracks_removed > 0);
                        poll_delay = if changed {
                            Duration::from_secs(15)
                        } else {
                            (poll_delay * 2).min(Duration::from_secs(300))
                        };
                        next_poll = Instant::now() + poll_delay;
                        let current = worker_settings.snapshot();
                        if current.watch_library {
                            let roots: Vec<_> =
                                current.library_folders.iter().map(PathBuf::from).collect();
                            let _ = watcher.apply_roots(&roots);
                        }
                    }
                    let mut state = worker_control.state.lock();
                    match result {
                        Ok(summary) => {
                            if worker_control.finish_pass(&mut state, summary) {
                                watcher.mark_reconciled(&options.roots);
                            }

                        }
                        Err(error) => {
                            state.state = ScanJobState::Failed;
                            state.error = Some(error.to_string());
                        }
                    }
                    if let Err(error) = worker_control.persist(&state) {
                        state.state = ScanJobState::Failed;
                        state.error = Some(match worker_settings.resolved_locale() {
                            crate::i18n::AppLocale::ZhCn => format!("保存扫描结果失败：{error}"),
                            crate::i18n::AppLocale::EnUs => {
                                format!("Failed to save scan result: {error}")
                            }
                        });
                    }
                    worker_control.publish(&state);
                }
            })?;
        Ok(Self {
            control,
            commands,
            worker: Mutex::new(Some(worker)),
            settings,
            cover_cache_dir,
            scanner,
            watcher,
        })
    }

    pub fn snapshot(&self) -> ScanJobSnapshot {
        self.control.state.lock().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<ScanJobSnapshot> {
        self.control.changes.subscribe()
    }

    /// Re-synchronizes SQLite `library_exclusions` merged with settings exclusions into the watcher.
    pub fn sync_exclusions(&self) -> CoreResult<Vec<String>> {
        let extra = self.settings.snapshot().library_exclusions;
        self.watcher
            .sync_exclusions_from_db(self.scanner.db(), &extra)
    }

    /// Starts a manual scan for an explicit subset of folder roots (e.g. from ImportDialog selection).
    pub fn scan_roots(&self, roots: Vec<PathBuf>, mode: ScanMode) -> CoreResult<u64> {
        if roots.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.settings.resolved_locale(),
                "请先选择音乐文件夹",
                "Please select a music folder first",
            )));
        }
        self.control.begin(
            ScanOptions {
                roots,
                mode,
                cover_cache_dir: Some(self.cover_cache_dir.clone()),
                ..Default::default()
            },
            false,
            &self.scanner,
            &self.commands,
        )
    }

    pub fn scan_configured(&self, mode: ScanMode) -> CoreResult<u64> {
        let roots: Vec<PathBuf> = self
            .settings
            .snapshot()
            .library_folders
            .iter()
            .map(PathBuf::from)
            .collect();
        if roots.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.settings.resolved_locale(),
                "请先添加音乐文件夹",
                "Please add a music folder first",
            )));
        }
        self.control.begin(
            ScanOptions {
                roots,
                mode,
                cover_cache_dir: Some(self.cover_cache_dir.clone()),
                ..Default::default()
            },
            false,
            &self.scanner,
            &self.commands,
        )
    }

    fn transition(&self, job_id: u64, next: ScanJobState) -> CoreResult<()> {
        let locale = self.settings.resolved_locale();
        let mut state = self.control.state.lock();
        if self.control.stopped.load(Ordering::SeqCst) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped").into(),
            ));
        }
        if self.control.resetting.load(Ordering::SeqCst) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "媒体库正在重置", "Library is resetting").into(),
            ));
        }
        if state.job_id != job_id || !state.state.is_active() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "扫描任务已结束或已被新任务替代",
                    "Scan job has finished or been replaced by a new job",
                )
                .into(),
            ));
        }
        let valid = match next {
            ScanJobState::PauseRequested => state.state == ScanJobState::Running,
            ScanJobState::Running => matches!(
                state.state,
                ScanJobState::Paused | ScanJobState::PauseRequested
            ),
            ScanJobState::Cancelling => true,
            _ => false,
        };
        if !valid {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "当前扫描状态不支持此操作",
                    "This operation is not supported in the current scan state",
                )
                .into(),
            ));
        }
        let mut updated = state.clone();
        updated.state = next;
        self.control.persist(&updated)?;
        *state = updated;
        self.control.publish(&state);
        self.control.wake.notify_all();
        Ok(())
    }

    /// Explicit full import. A durable job ACK, not the picker or eventual completion, registers its roots.
    pub fn import_roots(&self, roots: Vec<PathBuf>) -> CoreResult<u64> {
        let locale = self.settings.resolved_locale();
        if roots.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请先选择音乐文件夹",
                "Please select a music folder first",
            )));
        }
        // Only the trusted picker/saved-root caller reaches this port. A stale
        // filesystem grant is an admission failure, not a watched directory.
        for root in &roots {
            if !root.is_dir() {
                return Err(CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("无法读取所选文件夹：{}", root.display())
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Unable to read selected folder: {}", root.display())
                    }
                }));
            }
        }
        let id=self.control.begin(
            ScanOptions { roots:roots.clone(), mode:ScanMode::Full, cover_cache_dir:Some(self.cover_cache_dir.clone()), ..Default::default() },
            true,&self.scanner,&self.commands,
        )?;
        // Electron scan.start resolves on the first durable job ACK, rather than
        // at completion. Register only these roots; later failures keep committed work.
        let settings=self.settings.update(|s| {
            for r in &roots { let path=twilight_db::identity::normalize_portable_library_path(&r.to_string_lossy());
                if !s.library_folders.iter().any(|p|twilight_db::identity::normalize_portable_library_path(p).eq_ignore_ascii_case(&path)){s.library_folders.push(path);}
            }
        })?;
        if settings.watch_library {self.watcher.apply_roots(&settings.library_folders.iter().map(PathBuf::from).collect::<Vec<_>>())?;}
        Ok(id)
    }

    pub fn pause(&self, job_id: u64) -> CoreResult<()> {
        self.transition(job_id, ScanJobState::PauseRequested)
    }

    fn restart_interrupted(&self, job_id: u64, desired: ScanJobState, import_control:bool) -> CoreResult<bool> {
        let locale = self.settings.resolved_locale();
        {
            let mut state = self.control.state.lock();
            if self.control.resetting.load(Ordering::SeqCst) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "媒体库正在重置", "Library is resetting").into(),
                ));
            }
            if state.job_id == job_id && (state.state==ScanJobState::Interrupted || (import_control&&!state.roots.is_empty()&&matches!(state.state,ScanJobState::Failed|ScanJobState::Cancelled))) {
                if self.control.stopped.load(Ordering::SeqCst) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped")
                            .into(),
                    ));
                }
                let mut next = state.clone();
                next.state = desired;
                next.progress = ScanProgress::default();
                next.error = None;
                self.control.persist(&next)?;
                self.commands
                    .send(WorkerCommand::Start(ScanOptions {
                        roots: next.roots.clone(),
                        mode: next.mode,
                        cover_cache_dir: Some(self.cover_cache_dir.clone()),
                        ..Default::default()
                    },false))
                    .map_err(|_| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "扫描服务已停止",
                                "Scan service is stopped",
                            )
                            .into(),
                        )
                    })?;
                *state = next;
                self.control.publish(&state);
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn resume_import(&self, job_id:u64)->CoreResult<()> {
        if self.restart_interrupted(job_id,ScanJobState::Running,true)? {return Ok(())}
        self.resume(job_id)
    }
    pub fn resume(&self, job_id: u64) -> CoreResult<()> {
        if self.restart_interrupted(job_id, ScanJobState::Running,false)? {
            return Ok(());
        }
        self.transition(job_id, ScanJobState::Running)
    }

    pub fn cancel(&self, job_id: u64) -> CoreResult<()> {
        let locale = self.settings.resolved_locale();
        {
            let mut state = self.control.state.lock();
            if self.control.resetting.load(Ordering::SeqCst) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "媒体库正在重置", "Library is resetting").into(),
                ));
            }
            if state.job_id == job_id && state.state == ScanJobState::Interrupted {
                let mut next = state.clone();
                next.state = ScanJobState::Cancelled;
                self.control.persist(&next)?;
                *state = next;
                self.control.publish(&state);
                return Ok(());
            }
        }
        self.transition(job_id, ScanJobState::Cancelling)
    }

    /// Accepted maintenance outlives the initiating page. Reserve the job lane,
    /// interrupt active work, then check the caller's revision in the DB write.
    pub fn reset_library(
        &self,
        revision: i64,
    ) -> CoreResult<twilight_db::library::LibraryResetResult> {
        let locale = self.settings.resolved_locale();
        let (completed, result) = crossbeam_channel::bounded(1);
        self.reserve_maintenance(WorkerCommand::Reset(revision, completed))?;
        result.recv().map_err(|_| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "重置服务已停止", "Reset service is stopped").into(),
            )
        })?
    }

    fn reserve_maintenance(&self, command: WorkerCommand) -> CoreResult<(u64, ScanJobState)> {
        let locale = self.settings.resolved_locale();
        {
            let mut state = self.control.state.lock();
            if self.control.stopped.load(Ordering::SeqCst) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped").into(),
                ));
            }
            if self.control.resetting.load(Ordering::SeqCst) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "媒体库正在重置", "Library is resetting").into(),
                ));
            }
            let prior = (state.job_id, state.state);
            if matches!(
                state.state,
                ScanJobState::Running | ScanJobState::PauseRequested | ScanJobState::Paused
            ) {
                let mut next = state.clone();
                next.state = ScanJobState::Interrupting;
                self.control.persist(&next)?;
                *state = next;
                self.control.publish(&state);
            }
            self.control.resetting.store(true, Ordering::SeqCst);
            if self.commands.send(command).is_err() {
                self.control.resetting.store(false, Ordering::SeqCst);
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "扫描服务已停止", "Scan service is stopped").into(),
                ));
            }
            self.control.wake.notify_all();
            Ok(prior)
        }
    }

    /// Interrupt the active scan at its durable checkpoint while a confirmed file operation
    /// owns the same lane. Previously running work is resumed; paused work stays resumable.
    pub fn maintain_files<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> CoreResult<(R, Option<String>)> {
        let locale = self.settings.resolved_locale();
        let (send, recv) = crossbeam_channel::bounded(1);
        let control = self.control.clone();
        let (id, state) =
            self.reserve_maintenance(WorkerCommand::MaintainFiles(Box::new(move || {
                let result = work();
                control.resetting.store(false, Ordering::SeqCst);
                let _ = send.send(result);
            })))?;
        let value = recv.recv().map_err(|_| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "文件维护已停止", "File maintenance is stopped").into(),
            )
        })?;
        let target = match state {
            ScanJobState::Running => Some(ScanJobState::Running),
            ScanJobState::PauseRequested | ScanJobState::Paused => {
                Some(ScanJobState::PauseRequested)
            }
            _ => None,
        };
        let warning = target
            .and_then(|target| self.restart_interrupted(id, target, false).err())
            .map(|e| match locale {
                crate::i18n::AppLocale::ZhCn => format!("扫描未恢复：{e}"),
                crate::i18n::AppLocale::EnUs => format!("Scan was not resumed: {e}"),
            });
        Ok((value, warning))
    }

    pub fn shutdown(&self) {
        if self.control.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut state = self.control.state.lock();
            if matches!(
                state.state,
                ScanJobState::Running | ScanJobState::PauseRequested | ScanJobState::Paused
            ) {
                state.state = ScanJobState::Interrupting;
            }
            self.control.wake.notify_all();
        }
        let _ = self.commands.send(WorkerCommand::Shutdown);
        if let Some(worker) = self.worker.lock().take() {
            let _ = worker.join();
        }
    }
}

impl Drop for LibraryScanService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_accepted_during_commit_can_still_cancel_the_finishing_scan() {
        let dir = tempfile::tempdir().unwrap();
        let initial = ScanJobSnapshot {
            state: ScanJobState::PauseRequested,
            ..Default::default()
        };
        let (changes, mut rx) = watch::channel(initial.clone());
        let control = JobControl {
            state: Mutex::new(initial),
            wake: Condvar::new(),
            changes,
            journal_path: dir.path().join("scan.json"),
            stopped: false.into(),
            resetting: false.into(),
            settings: None,
        };
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut state = control.state.lock();
                let reconciled = control.finish_pass(
                    &mut state,
                    crate::scanner::ScanSummary {
                        tracks_removed: 3,
                        ..Default::default()
                    },
                );
                (reconciled, state.clone())
            });
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let paused = rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(3), rx.changed()).await
            });
            // Release the worker even if a regression prevented its paused publication.
            {
                let mut state = control.state.lock();
                state.state = ScanJobState::Cancelling;
                control.wake.notify_all();
            }
            paused.unwrap().unwrap();
            assert_eq!(rx.borrow().state, ScanJobState::Paused);
            let (reconciled, state) = worker.join().unwrap();
            assert!(!reconciled);
            assert_eq!(state.state, ScanJobState::Cancelled);
            assert_eq!(state.removed_tracks, 3);
        });
    }
}
