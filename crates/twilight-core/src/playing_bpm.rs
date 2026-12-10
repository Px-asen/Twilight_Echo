//! A playback-scoped observer with one cache writer. Only an acknowledged local
//! decoder source can enqueue background analysis; audio ticks never wait for IO.
use crate::error::{CoreError, CoreResult};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tae::{AnalysisOutput, AnalysisPriority, AnalysisTask, AudioAnalysisPool};
use twilight_db::{TwilightDb, bpm, queue::QueueEntryView};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, try_clear_json_file_artifacts,
    write_json_value_atomic,
};

type Key = (String, String);
const OPTS: JsonFileOptions<'static> = JsonFileOptions {
    label: "bpm-analysis-cache.json",
    max_bytes: 128 * 1024 * 1024,
};
#[derive(Serialize, Deserialize)]
struct Cache {
    version: u8,
    entries: HashMap<String, Value>,
}
impl Cache {
    fn read(path: &Path) -> Self {
        match load_json_file_with_backup(path, OPTS, |d: &Self| d.version == 1) {
            Ok(JsonFileLoadResult::Loaded(d) | JsonFileLoadResult::Recovered { value: d, .. }) => d,
            _ => Self {
                version: 1,
                entries: Default::default(),
            },
        }
    }
    fn put(&mut self, key: String, v: Value) {
        self.entries.insert(key, v);
        if self.entries.len() > 2048 {
            let mut order = self
                .entries
                .iter()
                .map(|(k, v)| (v["analyzedAt"].as_str().unwrap_or("").to_owned(), k.clone()))
                .collect::<Vec<_>>();
            order.sort_unstable();
            for (_, k) in order.into_iter().take(self.entries.len() - 2048) {
                self.entries.remove(&k);
            }
        }
    }
}
fn cache_key(path: &Path) -> CoreResult<String> {
    cache_key_for(path, crate::i18n::AppLocale::ZhCn)
}
fn cache_key_for(path: &Path, locale: crate::i18n::AppLocale) -> CoreResult<String> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "BPM 来源不是文件",
            "BPM source is not a file",
        )));
    }
    let mtime = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(CoreError::invalid_arg)?
        .as_millis();
    let s = path.to_string_lossy();
    let s = if cfg!(windows) {
        s.replace('/', "\\").to_lowercase()
    } else {
        s.to_lowercase()
    };
    Ok(format!("{s}|{}|{mtime}|1", meta.len()))
}
fn usable(v: &Value) -> bool {
    v["source"] == "analyzed"
        && v["analyzedAt"].is_string()
        && v["algorithmVersion"] == 1
        && v["confidence"].as_f64().is_some_and(f64::is_finite)
        && v["bpm"].as_f64().is_some_and(|b| b.is_finite() && b > 0.)
}
struct Request {
    key: Key,
    file: String,
    tag: Option<f64>,
    snapshot_analysis: Option<Value>,
    pool: Arc<AudioAnalysisPool>,
    generation: u64,
}
enum Work {
    Analyze(Request),
    Clear(Sender<CoreResult<()>>),
    Stop,
}
#[derive(Default)]
struct State {
    observed: Option<Key>,
    selected: Option<Key>,
    bpm: Option<f64>,
    pending: HashSet<Key>,
}
pub(super) struct Observer {
    db: TwilightDb,
    path: PathBuf,
    state: Arc<Mutex<State>>,
    epoch: Arc<AtomicU64>,
    enabled: AtomicBool,
    stopped: AtomicBool,
    worker: Mutex<Option<(Sender<Work>, JoinHandle<()>)>>,
    settings: std::sync::Arc<std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>>,
}
impl Observer {
    pub fn new(db: TwilightDb, path: PathBuf, enabled: bool) -> Self {
        Self {
            db,
            path,
            state: Default::default(),
            epoch: Default::default(),
            enabled: AtomicBool::new(enabled),
            stopped: AtomicBool::new(false),
            worker: Default::default(),
            settings: std::sync::Arc::new(std::sync::OnceLock::new()),
        }
    }
    pub(crate) fn attach_settings(&self, settings: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
    }
    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }
    fn send(&self, work: Work) -> CoreResult<()> {
        let locale = self.resolved_locale();
        let mut worker = self.worker.lock();
        if self.stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "BPM 分析已关闭", "BPM analysis is closed").into(),
            ));
        }
        if worker.is_none() {
            let (tx, rx) = unbounded();
            let (db, path, state, epoch, settings) = (
                self.db.clone(),
                self.path.clone(),
                self.state.clone(),
                self.epoch.clone(),
                self.settings.clone(),
            );
            let thread = thread::Builder::new()
                .name("twilight-bpm-results".into())
                .spawn(move || run(rx, db, path, state, epoch, settings))?;
            *worker = Some((tx, thread))
        }
        worker
            .as_ref()
            .unwrap()
            .0
            .send(work)
            .map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "BPM 工作队列已关闭", "BPM work queue is closed")
                        .into(),
                )
            })
    }
    pub fn enable(&self, v: bool) {
        self.enabled.store(v, Ordering::Release);
        if !v {
            self.state.lock().observed = None
        }
    }
    pub fn observe(
        &self,
        entry: &QueueEntryView,
        source: &str,
        playing: bool,
        pool: &Arc<AudioAnalysisPool>,
    ) {
        let mut state = self.state.lock();
        if !playing
            || !self.enabled.load(Ordering::Acquire)
            || self.stopped.load(Ordering::Acquire)
            || !Path::new(source).is_absolute()
        {
            state.observed = None;
            return;
        }
        if state
            .observed
            .as_ref()
            .is_some_and(|(id, path)| id == &entry.track_id && path == source)
        {
            return;
        }
        let key = (entry.track_id.clone(), source.to_owned());
        state.observed = Some(key.clone());
        if state.selected.as_ref() != Some(&key) {
            state.selected = Some(key.clone());
            state.bpm = None;
        }
        let snap = entry
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        // For a CUE/SACD locator the source's filePath, rather than an arbitrary
        // URL or provider identity, identifies the local file authorized by playback.
        let expected = entry
            .track
            .as_ref()
            .map(|t| t.portable_path.as_str())
            .or_else(|| snap.as_ref()?.get("filePath")?.as_str());
        let Some(file) = expected.filter(|p| {
            bpm::same_path(p, source)
                || (p.to_ascii_lowercase().ends_with(".iso")
                    && source
                        .split_once("?area=")
                        .is_some_and(|(base, _)| bpm::same_path(p, base)))
        }) else {
            return;
        };
        if !state.pending.insert(key.clone()) {
            return;
        }
        let request = Request {
            key: key.clone(),
            file: file.into(),
            tag: snap.as_ref().and_then(|v| v["bpm"].as_f64()),
            snapshot_analysis: snap.and_then(|v| v.get("bpmAnalysis").cloned()),
            pool: pool.clone(),
            generation: self.epoch.load(Ordering::Acquire),
        };
        drop(state);
        if let Err(e) = self.send(Work::Analyze(request)) {
            self.state.lock().pending.remove(&key);
            tracing::warn!("BPM: {e}");
        }
    }
    pub fn published(&self, id: &str, path: &str) -> Option<f64> {
        let s = self.state.lock();
        s.selected
            .as_ref()
            .filter(|(i, p)| i == id && bpm::same_path(path, p))
            .and(s.bpm)
    }
    pub fn size(&self) -> CoreResult<u64> {
        match fs::metadata(&self.path) {
            Ok(m) => Ok(m.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e.into()),
        }
    }
    pub fn clear(&self) -> CoreResult<()> {
        let (tx, rx) = bounded(1);
        {
            let mut state = self.state.lock();
            self.epoch.fetch_add(1, Ordering::AcqRel);
            state.bpm = None;
            state.pending.clear();
            // Do not immediately re-analyze the record whose displayed result was cleared.
            // Keep 'observed' until the next play/resume transition.
            self.send(Work::Clear(tx))?;
        }
        rx.recv()
            .map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "BPM 缓存清理未完成",
                        "BPM cache cleanup did not complete",
                    )
                    .into(),
                )
            })?
    }
    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let job = self.worker.lock().take();
        if let Some((tx, job)) = job {
            let _ = tx.send(Work::Stop);
            let _ = job.join();
        }
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        self.shutdown()
    }
}
fn run(
    rx: Receiver<Work>,
    db: TwilightDb,
    path: PathBuf,
    state: Arc<Mutex<State>>,
    epoch: Arc<AtomicU64>,
    settings: std::sync::Arc<std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>>,
) {
    let mut failures = HashMap::<String, Instant>::new();
    while let Ok(work) = rx.recv() {
        match work {
            Work::Stop => return,
            Work::Clear(reply) => {
                let res = try_clear_json_file_artifacts(&path)
                    .map_err(CoreError::from)
                    .and_then(|()| bpm::clear(&db).map(|_| ()).map_err(CoreError::from));
                failures.clear();
                let _ = reply.send(res);
            }
            Work::Analyze(job) => {
                let valid = || epoch.load(Ordering::Acquire) == job.generation;
                if !valid() {
                    continue;
                }
                let result = analyze(&db, &path, &job, &mut failures, valid, &settings);
                let mut st = state.lock();
                if valid() {
                    st.pending.remove(&job.key);
                    match result {
                        Ok(v) => {
                            if st.selected.as_ref() == Some(&job.key) {
                                st.bpm = v
                            }
                        }
                        Err(e) => tracing::warn!("BPM analysis: {e}"),
                    }
                }
            }
        }
    }
}
fn analyze(
    db: &TwilightDb,
    cache_path: &Path,
    job: &Request,
    failures: &mut HashMap<String, Instant>,
    valid: impl Fn() -> bool,
    settings: &std::sync::Arc<std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>>,
) -> CoreResult<Option<f64>> {
    let (id, path) = (&job.key.0, &job.file);
    let input = bpm::source(db, id, path)?;
    if let Some(b) = input
        .as_ref()
        .and_then(|s| s.analysis.as_ref())
        .or_else(|| {
            if input.is_none() {
                job.snapshot_analysis.as_ref()
            } else {
                None
            }
        })
        .and_then(|v| v["bpm"].as_f64())
        .filter(|b| *b > 0.)
    {
        return Ok(Some(b));
    }
    let key = cache_key(Path::new(path))?;
    failures.retain(|_, t| t.elapsed() < Duration::from_secs(600));
    if failures.contains_key(&key) {
        return Ok(None);
    }
    let mut cache = Cache::read(cache_path);
    let analysis = if let Some(v) = cache.entries.get(&key).filter(|v| usable(v)) {
        v.clone()
    } else {
        let tag = input
            .as_ref()
            .and_then(|s| s.tag)
            .or(job.tag)
            .filter(|b| (30. ..=300.).contains(b));
        let rx = job.pool.submit(
            AnalysisPriority::Normal,
            AnalysisTask::Bpm {
                source: path.clone(),
                options_json: tag.map(|n| serde_json::json!({"referenceBpm":n}).to_string()),
            },
            None,
        )?;
        let output = rx
            .recv()
            .map_err(|_| {
                let locale = settings
                    .get()
                    .and_then(std::sync::Weak::upgrade)
                    .map(|s| s.resolved_locale())
                    .unwrap_or(crate::i18n::AppLocale::ZhCn);
                CoreError::Conflict(
                    crate::i18n::pick(locale, "BPM 解码器已关闭", "BPM decoder is closed").into(),
                )
            })?;
        let v = match output {
            Ok(AnalysisOutput::Bpm(b)) => b.recording_analysis(),
            Err(e) => {
                failures.insert(key, Instant::now());
                return Err(e.into());
            }
            _ => None,
        };
        let Some(v) = v else {
            failures.insert(key, Instant::now());
            return Ok(None);
        };
        if !valid() || cache_key(Path::new(path))? != key {
            return Ok(None);
        }
        cache.put(key.clone(), v.clone());
        write_json_value_atomic(cache_path, &cache, OPTS, |c| c.version == 1)?;
        v
    };
    if !valid() || cache_key(Path::new(path))? != key {
        return Ok(None);
    }
    if let Some(input) = input
        && !bpm::save(db, &input.recording, &analysis)?
    {
        return Ok(None);
    }
    Ok(analysis["bpm"].as_f64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tae::AnalysisPoolConfig;
    #[test]
    fn unindexed_local_recording_reuses_the_portable_cache_and_rejects_changed_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("Recording.wav");
        // Deliberately not decodable: the hit must not dispatch a decoder.
        fs::write(&p, b"same bytes").unwrap();
        let path = p.to_str().unwrap().to_string();
        let key = cache_key(&p).unwrap();
        let cache_path = tmp.path().join("bpm-analysis-cache.json");
        let v = serde_json::json!({"bpm":103.7,"confidence":0.003,"source":"analyzed","analyzedAt":"2026-01-02T03:04:05Z","algorithmVersion":1});
        let mut entries = HashMap::new();
        entries.insert(key.clone(), v);
        fs::write(
            &cache_path,
            serde_json::to_vec(&Cache {
                version: 1,
                entries,
            })
            .unwrap(),
        )
        .unwrap();
        let job = Request {
            key: ("not-indexed".into(), path.clone()),
            file: path,
            tag: None,
            snapshot_analysis: None,
            pool: Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig::default())),
            generation: 0,
        };
        let db = TwilightDb::open_in_memory().unwrap();
        let mut failures = HashMap::new();
        let settings = Default::default();
        assert_eq!(
            analyze(&db, &cache_path, &job, &mut failures, || true, &settings).unwrap(),
            Some(103.7)
        );
        assert_eq!(
            analyze(&db, &cache_path, &job, &mut failures, || false, &settings).unwrap(),
            None
        );
        fs::write(&p, b"different length").unwrap();
        assert_ne!(cache_key(&p).unwrap(), key);
        let observer = Observer::new(db, cache_path.clone(), true);
        observer.clear().unwrap();
        assert_eq!(observer.size().unwrap(), 0);
        assert!(!cache_path.exists());
    }
    #[test]
    fn the_cache_evicts_old_analysis_not_low_confidence_music() {
        let mut cache = Cache {
            version: 1,
            entries: HashMap::new(),
        };
        for n in 0..2049 {
            cache.put(n.to_string(),serde_json::json!({"analyzedAt":format!("2026-01-01T00:{:02}:{:02}Z",n/60,n%60),"confidence":if n==0{1.}else{0.001}}))
        }
        assert_eq!(cache.entries.len(), 2048);
        assert!(!cache.entries.contains_key("0"));
    }
}
