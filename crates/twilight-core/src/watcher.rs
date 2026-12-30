//! Filesystem watcher (`notify`) for local music folders with extension filtering,
//! exclusion & active-tag-write suppression, burst coalescing (> 256 events -> root reconcile),
//! and debounced callback dispatch.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use tracing::{debug, warn};
use twilight_db::identity::normalize_portable_library_path;

use crate::error::CoreResult;
use crate::scanner::{is_cue_sheet_path, is_supported_audio_path};

/// Coalescing burst threshold before collapsing folder churn to a full root reconcile.
pub const MAX_BATCHED_WATCH_EVENTS_PER_ROOT: usize = 256;
/// Default debounce interval matching main-process library watcher behavior.
pub const DEFAULT_WATCH_DEBOUNCE: Duration = Duration::from_millis(600);

/// Kind of filesystem mutation emitted after filtering and debouncing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchChangeKind {
    /// New or modified audio/CUE file.
    Upsert,
    /// Deleted audio/CUE file or removed directory.
    Remove,
    /// Directory churn or overflow requiring a scoped folder reconcile.
    Reconcile,
}

/// Coalesced change event queued for the library scanner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryWatchChange {
    /// Root folder under which the event occurred.
    pub root: PathBuf,
    /// Affected file or directory path.
    pub path: PathBuf,
    /// Change classification.
    pub kind: WatchChangeKind,
}

/// Per-root runtime state exposed to UI/diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderWatchStatus {
    /// Watched folder path.
    pub root: PathBuf,
    /// `true` when `notify` is actively watching this root.
    pub active: bool,
    /// Optional last watcher initialization/runtime error.
    pub last_error: Option<String>,
    /// Total coalesced batches emitted for this root.
    pub batches_emitted: u64,
    pub last_event_at_ms: Option<u64>,
    pub last_reconcile_at_ms: Option<u64>,
}

/// Returns `true` if `path` has an audio or `.cue` extension watched by the library monitor.
pub fn is_watchable_library_path(path: &Path) -> bool {
    is_supported_audio_path(path) || is_cue_sheet_path(path)
}

/// Returns `true` when an event without a watchable audio/CUE extension likely represents
/// directory creation/rename/deletion so the parent directory reconciles cleanly.
pub fn looks_like_directory_event(path: &Path) -> bool {
    if is_watchable_library_path(path) {
        return false;
    }
    if path.extension().is_none() {
        return true;
    }
    path.is_dir()
}

type WatchCallback = Arc<dyn Fn(Vec<LibraryWatchChange>) + Send + Sync>;

enum WatchMessage {
    Event(notify::Result<Event>),
    DiscardPending(Sender<()>),
}

#[derive(Default)]
struct ExclusionSources {
    db: Vec<String>,
    extra: Vec<String>,
}

fn normalize_and_dedup_exclusions(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in paths {
        let norm = normalize_portable_library_path(&raw);
        if norm.is_empty() {
            continue;
        }
        if seen.insert(norm.to_lowercase()) {
            out.push(norm);
        }
    }
    out
}

/// Thread-safe filesystem watcher service coordinating `notify::RecommendedWatcher`
/// handles, debounce coalescing, exclusion filtering, and active write suppression.
pub struct LibraryWatcherService {
    pub(crate) scanner: Arc<std::sync::OnceLock<std::sync::Weak<crate::LibraryScanner>>>,
    debounce: Duration,
    roots: Arc<Mutex<Vec<PathBuf>>>,
    statuses: Arc<Mutex<BTreeMap<PathBuf, FolderWatchStatus>>>,
    exclusions: Arc<Mutex<Vec<String>>>,
    exclusion_sources: Mutex<ExclusionSources>,
    suppressed_paths: Arc<Mutex<HashSet<String>>>,
    pending_out: Arc<Mutex<Vec<LibraryWatchChange>>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    raw_tx: Sender<WatchMessage>,
    stop_flag: Arc<AtomicBool>,
    worker_handle: Mutex<Option<JoinHandle<()>>>,
}

impl LibraryWatcherService {
    /// Starts a new [`LibraryWatcherService`] with custom debounce duration and optional
    /// settled batch callback.
    pub fn start(debounce: Duration, on_batch: Option<WatchCallback>) -> CoreResult<Self> {
        let debounce = debounce.max(Duration::from_millis(50));
        let (raw_tx, raw_rx) = unbounded::<WatchMessage>();
        let roots = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let statuses = Arc::new(Mutex::new(BTreeMap::<PathBuf, FolderWatchStatus>::new()));
        let exclusions = Arc::new(Mutex::new(Vec::<String>::new()));
        let suppressed_paths = Arc::new(Mutex::new(HashSet::<String>::new()));
        let pending_out = Arc::new(Mutex::new(Vec::<LibraryWatchChange>::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let tx_clone = raw_tx.clone();
        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx_clone.send(WatchMessage::Event(res));
        })?;

        let scanner = Arc::new(std::sync::OnceLock::new());
        let handle = spawn_debounce_worker(DebounceWorkerCtx {
            scanner: scanner.clone(),
            debounce,
            rx: raw_rx,
            roots: Arc::clone(&roots),
            statuses: Arc::clone(&statuses),
            exclusions: Arc::clone(&exclusions),
            suppressed: Arc::clone(&suppressed_paths),
            pending_out: Arc::clone(&pending_out),
            stop: Arc::clone(&stop_flag),
            on_batch,
        })?;

        Ok(Self {
            scanner,
            debounce,
            roots,
            statuses,
            exclusions,
            exclusion_sources: Mutex::new(ExclusionSources::default()),
            suppressed_paths,
            pending_out,
            watcher: Mutex::new(Some(watcher)),
            raw_tx,
            stop_flag,
            worker_handle: Mutex::new(Some(handle)),
        })
    }

    /// Replaces the set of actively watched root directories.
    pub fn apply_roots(&self, next_roots: &[PathBuf]) -> CoreResult<()> {
        let mut watcher_guard = self.watcher.lock();
        let Some(watcher) = watcher_guard.as_mut() else {
            return Ok(());
        };

        let mut prev_roots = self.roots.lock();
        let next_set: HashSet<PathBuf> = next_roots.iter().cloned().collect();
        for old in prev_roots.iter() {
            if !next_set.contains(old) {
                let _ = watcher.unwatch(old);
            }
        }

        let mut st_guard = self.statuses.lock();
        st_guard.retain(|k, _| next_set.contains(k));

        let mut active_list = Vec::new();
        for root in next_roots {
            let already = prev_roots.contains(root) && st_guard.get(root).is_some_and(|s| s.active);
            if !already {
                match watcher.watch(root, RecursiveMode::Recursive) {
                    Ok(()) => {
                        debug!(path = %root.display(), "watching music library root");
                        st_guard.insert(
                            root.clone(),
                            FolderWatchStatus {
                                root: root.clone(),
                                active: true,
                                last_error: None,
                                batches_emitted: 0,
                                last_event_at_ms: None,
                                last_reconcile_at_ms: None,
                            },
                        );
                    }
                    Err(err) => {
                        warn!(path = %root.display(), error = %err, "failed to watch library root");
                        st_guard.insert(
                            root.clone(),
                            FolderWatchStatus {
                                root: root.clone(),
                                active: false,
                                last_error: Some(err.to_string()),
                                batches_emitted: 0,
                                last_event_at_ms: None,
                                last_reconcile_at_ms: None,
                            },
                        );
                    }
                }
            }
            active_list.push(root.clone());
        }
        *prev_roots = active_list;
        Ok(())
    }

    /// Updates settings/extra excluded path prefixes ignored by the watcher while preserving
    /// any exclusions synced from SQLite `library_exclusions`.
    pub fn set_exclusions(&self, paths: Vec<String>) {
        let mut sources = self.exclusion_sources.lock();
        sources.extra = normalize_and_dedup_exclusions(paths);
        let merged = normalize_and_dedup_exclusions(
            sources
                .db
                .iter()
                .cloned()
                .chain(sources.extra.iter().cloned()),
        );
        *self.exclusions.lock() = merged;
    }

    /// Returns a snapshot of the watcher's current normalized excluded paths.
    pub fn exclusions(&self) -> Vec<String> {
        self.exclusions.lock().clone()
    }

    /// Reads `library_exclusions` from SQLite, merges `extra_paths` (updating stored settings/extra
    /// exclusions when non-empty and preserving previously stored settings/extra exclusions when
    /// `extra_paths` is empty), updates the watcher's live exclusion list, and returns the merged list.
    pub fn sync_exclusions_from_db(
        &self,
        db: &twilight_db::TwilightDb,
        extra_paths: &[String],
    ) -> CoreResult<Vec<String>> {
        let records = twilight_db::music_preferences::exclusions::list_exclusions(db)?;
        let db_norm = normalize_and_dedup_exclusions(records.into_iter().map(|r| r.path));
        let mut sources = self.exclusion_sources.lock();
        sources.db = db_norm;
        if !extra_paths.is_empty() {
            sources.extra = normalize_and_dedup_exclusions(extra_paths.iter().cloned());
        }
        let merged = normalize_and_dedup_exclusions(
            sources
                .db
                .iter()
                .cloned()
                .chain(sources.extra.iter().cloned()),
        );
        *self.exclusions.lock() = merged.clone();
        Ok(merged)
    }

    /// Marks `path` as undergoing an internal metadata/tag write so watcher events on it are suppressed.
    pub fn suppress_path(&self, path: &Path) {
        let norm = normalize_portable_library_path(&path.to_string_lossy()).to_lowercase();
        self.suppressed_paths.lock().insert(norm);
    }

    /// Releases internal write suppression for `path`.
    pub fn unsuppress_path(&self, path: &Path) {
        let norm = normalize_portable_library_path(&path.to_string_lossy()).to_lowercase();
        self.suppressed_paths.lock().remove(&norm);
    }

    /// Injects a synthetic `notify::Event` into the debounce pipeline (used for deterministic tests).
    pub fn push_synthetic_event(&self, event: Event) {
        let _ = self.raw_tx.send(WatchMessage::Event(Ok(event)));
    }

    /// Clears both debouncing and settled work at the reset boundary. Events
    /// received afterward remain eligible for normal folder monitoring.
    pub fn discard_pending_changes(&self) {
        let (done, completed) = crossbeam_channel::bounded(1);
        if self.raw_tx.send(WatchMessage::DiscardPending(done)).is_ok() {
            let _ = completed.recv();
        }
    }

    /// Drains all settled batches accumulated when no callback was configured (or alongside it).
    pub fn drain_settled_changes(&self) -> Vec<LibraryWatchChange> {
        let mut guard = self.pending_out.lock();
        std::mem::take(&mut *guard)
    }

    /// Returns per-root watcher status snapshots.
    pub fn status(&self) -> Vec<FolderWatchStatus> {
        self.statuses.lock().values().cloned().collect()
    }

    pub fn mark_reconciled(&self, roots: &[PathBuf]) {
        let mut statuses = self.statuses.lock();
        for root in roots {
            if let Some(status) = statuses.get_mut(root) {
                status.last_reconcile_at_ms = Some(epoch_ms());
            }
        }
    }

    /// Returns the configured debounce duration.
    pub fn debounce_duration(&self) -> Duration {
        self.debounce
    }
}

impl Drop for LibraryWatcherService {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.watcher.lock().take();
        if let Some(handle) = self.worker_handle.lock().take() {
            let _ = handle.join();
        }
    }
}

struct DebounceWorkerCtx {
    scanner: Arc<std::sync::OnceLock<std::sync::Weak<crate::LibraryScanner>>>,
    debounce: Duration,
    rx: Receiver<WatchMessage>,
    roots: Arc<Mutex<Vec<PathBuf>>>,
    statuses: Arc<Mutex<BTreeMap<PathBuf, FolderWatchStatus>>>,
    exclusions: Arc<Mutex<Vec<String>>>,
    suppressed: Arc<Mutex<HashSet<String>>>,
    pending_out: Arc<Mutex<Vec<LibraryWatchChange>>>,
    stop: Arc<AtomicBool>,
    on_batch: Option<WatchCallback>,
}

fn spawn_debounce_worker(ctx: DebounceWorkerCtx) -> CoreResult<JoinHandle<()>> {
    thread::Builder::new()
        .name("twilight-library-watcher".to_string())
        .spawn(move || {
            let mut staged: BTreeMap<(PathBuf, PathBuf), WatchChangeKind> = BTreeMap::new();
            let mut last_event: Option<Instant> = None;

            loop {
                if ctx.stop.load(Ordering::SeqCst) {
                    break;
                }

                let wait = if staged.is_empty() {
                    Duration::from_millis(100)
                } else {
                    let elapsed = last_event.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
                    ctx.debounce
                        .saturating_sub(elapsed)
                        .min(Duration::from_millis(50))
                };

                match ctx.rx.recv_timeout(wait) {
                    Ok(WatchMessage::DiscardPending(done)) => {
                        staged.clear();
                        last_event = None;
                        ctx.pending_out.lock().clear();
                        let _ = done.send(());
                    }
                    Ok(WatchMessage::Event(Ok(event))) => {
                        ingest_raw_event(
                            &event,
                            ctx.scanner.get().and_then(std::sync::Weak::upgrade).as_deref(),
                            &ctx.roots.lock(),
                            &ctx.exclusions.lock(),
                            &ctx.suppressed.lock(),
                            &mut staged,
                        );
                        if !staged.is_empty() {
                            last_event = Some(Instant::now());
                        }
                    }
                    Ok(WatchMessage::Event(Err(err))) => {
                        warn!(error = %err, "notify watcher error");
                        for status in ctx.statuses.lock().values_mut() {
                            if err.paths.is_empty()
                                || err.paths.iter().any(|path| path.starts_with(&status.root))
                            {
                                status.active = false;
                                status.last_error = Some(err.to_string());
                            }
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }

                if let Some(t) = last_event
                    && t.elapsed() >= ctx.debounce
                    && !staged.is_empty()
                {
                    flush_staged_changes(&mut staged, &ctx);
                    last_event = None;
                }
            }
        })
        .map_err(Into::into)
}

fn ingest_raw_event(
    event: &Event,
    scanner: Option<&crate::LibraryScanner>,
    roots: &[PathBuf],
    exclusions: &[String],
    suppressed: &HashSet<String>,
    staged: &mut BTreeMap<(PathBuf, PathBuf), WatchChangeKind>,
) {
    if event.need_rescan() {
        // Backends may signal lost events with no affected paths. Reconcile all watched roots.
        staged.clear();
        for root in roots {
            staged.insert((root.clone(), root.clone()), WatchChangeKind::Reconcile);
        }
        return;
    }
    let base_kind = match event.kind {
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder) => {
            WatchChangeKind::Reconcile
        }
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            WatchChangeKind::Remove
        }
        EventKind::Create(_) | EventKind::Modify(_) => WatchChangeKind::Upsert,
        _ => return,
    };

    for path in &event.paths {
        let port = normalize_portable_library_path(&path.to_string_lossy()).to_lowercase();
        if suppressed.contains(&port)
            || exclusions.iter().any(|ex| {
                let ex_l = ex.to_lowercase();
                port == ex_l || port.starts_with(&format!("{ex_l}/"))
            })
        {
            continue;
        }

        let Some(root) = roots.iter().find(|r| {
            let r_port = normalize_portable_library_path(&r.to_string_lossy()).to_lowercase();
            port == r_port || port.starts_with(&format!("{r_port}/"))
        }) else {
            continue;
        };

        let effective = if base_kind == WatchChangeKind::Reconcile {
            Some((root.clone(), WatchChangeKind::Reconcile))
        } else if is_watchable_library_path(path) || scanner.is_some_and(|s| s.is_supported_audio_path(path)) {
            Some((path.clone(), base_kind))
        } else if looks_like_directory_event(path) {
            Some((
                path.parent().unwrap_or(root).to_path_buf(),
                WatchChangeKind::Reconcile,
            ))
        } else {
            None
        };

        if let Some((target_path, kind)) = effective {
            let root_key = (root.clone(), root.clone());
            let already_collapsed =
                staged.get(&root_key).copied() == Some(WatchChangeKind::Reconcile);
            let root_events = staged.keys().filter(|(r, _)| r == root).count();
            if already_collapsed || root_events >= MAX_BATCHED_WATCH_EVENTS_PER_ROOT {
                staged.retain(|(r, _), _| r != root);
                staged.insert(root_key, WatchChangeKind::Reconcile);
            } else {
                staged.insert((root.clone(), target_path), kind);
            }
        }
    }
}

fn flush_staged_changes(
    staged: &mut BTreeMap<(PathBuf, PathBuf), WatchChangeKind>,
    ctx: &DebounceWorkerCtx,
) {
    let drained = std::mem::take(staged);
    let mut batch = Vec::with_capacity(drained.len());
    let mut touched_roots = HashSet::new();
    for ((root, path), kind) in drained {
        touched_roots.insert(root.clone());
        batch.push(LibraryWatchChange { root, path, kind });
    }
    if batch.is_empty() {
        return;
    }

    {
        let mut st = ctx.statuses.lock();
        for r in touched_roots {
            if let Some(entry) = st.get_mut(&r) {
                entry.batches_emitted += 1;
                entry.last_event_at_ms = Some(epoch_ms());
            }
        }
    }
    ctx.pending_out.lock().extend(batch.clone());
    if let Some(ref cb) = ctx.on_batch {
        cb(batch);
    }
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |value| value.as_millis() as u64)
}
