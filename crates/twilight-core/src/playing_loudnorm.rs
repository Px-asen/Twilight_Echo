//! Compute a measurement for the selected decoder segment, never a ReplayGain tag.
//! The transport applies results through its occurrence-checked native queue rebind.
use crate::error::{CoreError, CoreResult};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::UNIX_EPOCH,
};
use tae::{
    AnalysisOutput, AnalysisPriority, AnalysisTask, AudioAnalysisPool, CueRange,
    LoudnessAnalysisCache, LoudnessAnalysisOptions, LoudnessAnalysisResult as Measurement,
    LoudnessCacheKeyInput, QueueItem, build_loudness_cache_key, current_loudness_algorithm_version,
};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, try_clear_json_file_artifacts,
    write_json_value_atomic,
};
const CACHE: JsonFileOptions<'static> = JsonFileOptions {
    label: "loudness-analysis-cache.json",
    max_bytes: 32 * 1024 * 1024,
};
#[derive(Debug, Clone, PartialEq)]
struct Key {
    entry: String,
    source: String,
    start: Option<f64>,
    end: Option<f64>,
    sub: Option<String>,
}
impl Key {
    fn of(i: &QueueItem) -> Self {
        Self {
            entry: i.id.clone(),
            source: i.source.clone(),
            start: i
                .cue_start_seconds
                .or(i.cue_range.as_ref().map(|r| r.start_ms as f64 / 1000.)),
            end: i.cue_end_seconds.or(i
                .cue_range
                .as_ref()
                .and_then(|r| r.end_ms.map(|v| v as f64 / 1000.))),
            sub: i.sub_track.clone(),
        }
    }
}
enum Work {
    Analyze(u64),
    Clear(Sender<CoreResult<()>>),
    Stop,
}
#[derive(Default)]
struct State {
    key: Option<Key>,
    value: Option<Measurement>,
    status: &'static str,
    pending: Option<(Key, Arc<AudioAnalysisPool>, u64)>,
}
pub(super) struct Observer {
    state: Arc<Mutex<State>>,
    epoch: Arc<AtomicU64>,
    stopped: AtomicBool,
    worker: Mutex<Option<(Sender<Work>, JoinHandle<()>)>>,
    path: PathBuf,
    settings: std::sync::Arc<std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>>,
}
impl Observer {
    pub fn new(path: PathBuf) -> Self {
        Self {
            state: Default::default(),
            epoch: Default::default(),
            stopped: AtomicBool::new(false),
            worker: Default::default(),
            path,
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
        let mut w = self.worker.lock();
        if self.stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "响度分析已关闭", "Loudness analysis is closed").into(),
            ));
        }
        if w.is_none() {
            let (tx, rx) = unbounded();
            let st = self.state.clone();
            let p = self.path.clone();
            let ep = self.epoch.clone();
            let thread = std::thread::Builder::new()
                .name("twilight-loudness-results".into())
                .spawn(move || worker(rx, st, p, ep))?;
            *w = Some((tx, thread));
        }
        w.as_ref()
            .unwrap()
            .0
            .send(work)
            .map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "响度工作队列已关闭",
                        "Loudness work queue is closed",
                    )
                    .into(),
                )
            })
    }
    pub fn observe(
        &self,
        item: &QueueItem,
        settings: Option<(f64, f64, f64, bool)>,
        meter: &tae::PlaybackInfo,
        pool: &Arc<AudioAnalysisPool>,
    ) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let mut s = self.state.lock();
        let Some((target, ceiling, preamp, engaged)) = settings.filter(|_| {
            matches!(
                meter.state,
                tae::PlaybackState::Playing | tae::PlaybackState::Paused
            )
        }) else {
            *s = State::default();
            return;
        };
        let k = Key::of(item);
        if s.key.as_ref() == Some(&k) {
            if let Some(v) = s.value.as_ref().filter(|v| {
                item.measured_integrated_lufs == Some(v.integrated_lufs)
                    && item.measured_true_peak_db == Some(v.true_peak_db)
            }) {
                let expected = (target - v.integrated_lufs + preamp).min(ceiling - v.true_peak_db);
                s.status = if !engaged {
                    "bypassed"
                } else if meter.loudnorm_active && (meter.replay_gain_db - expected).abs() < 0.002 {
                    "cached"
                } else {
                    "applying"
                };
            }
            return;
        }
        *s = State {
            key: Some(k.clone()),
            ..Default::default()
        };
        if !Path::new(
            k.source
                .split_once("?area=")
                .map_or(k.source.as_str(), |(v, _)| v),
        )
        .is_absolute()
        {
            s.status = "fallback";
            return;
        }
        let job_gen = self.epoch.load(Ordering::Acquire);
        s.status = "measuring";
        s.pending = Some((k, pool.clone(), job_gen));
        drop(s);
        if self.send(Work::Analyze(job_gen)).is_err() {
            self.state.lock().status = "unavailable";
        }
    }
    pub fn overlay(&self, i: &mut QueueItem) {
        let s = self.state.lock();
        if s.key.as_ref() == Some(&Key::of(i))
            && let Some(m) = &s.value
        {
            i.measured_integrated_lufs = Some(m.integrated_lufs);
            i.measured_true_peak_db = Some(m.true_peak_db)
        }
    }
    pub fn waveform_peaks_for_entry(&self, entry_id: &str) -> Option<String> {
        let s = self.state.lock();
        if s.key.as_ref().is_some_and(|k| k.entry == entry_id) {
            s.value
                .as_ref()
                .and_then(|m| m.waveform_peaks.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        } else {
            None
        }
    }
    pub fn copy(&self) -> &'static str {
        self.copy_for(self.resolved_locale())
    }
    pub fn copy_for(&self, locale: crate::i18n::AppLocale) -> &'static str {
        match self.state.lock().status {
            "applying" => crate::i18n::pick(
                locale,
                "Loudnorm：测量完成，等待引擎应用",
                "Loudnorm: measured, waiting for engine to apply",
            ),
            "bypassed" => crate::i18n::pick(
                locale,
                "Loudnorm：测量已缓存 · 当前旁路",
                "Loudnorm: measurement cached · bypassed",
            ),
            "cached" => crate::i18n::pick(
                locale,
                "Loudnorm：已用缓存测量增益",
                "Loudnorm: using cached gain measurement",
            ),
            "measuring" => crate::i18n::pick(
                locale,
                "Loudnorm：后台测量中（首播使用 Fallback）",
                "Loudnorm: measuring in background (using fallback for initial play)",
            ),
            "fallback" => crate::i18n::pick(
                locale,
                "Loudnorm：无测量，使用 Fallback",
                "Loudnorm: no measurement, using fallback",
            ),
            "unavailable" => crate::i18n::pick(
                locale,
                "Loudnorm：分析不可用（无 ebur128 或失败）",
                "Loudnorm: analysis unavailable (no ebur128 or failed)",
            ),
            _ => "",
        }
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
            let mut s = self.state.lock();
            self.epoch.fetch_add(1, Ordering::AcqRel);
            s.key = None;
            s.value = None;
            s.pending = None;
            s.status = "";
            self.send(Work::Clear(tx))?;
        }
        rx.recv()
            .map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "响度缓存清理未完成",
                        "Loudness cache cleanup did not complete",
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
        self.shutdown();
    }
}
fn worker(
    rx: Receiver<Work>,
    st: Arc<Mutex<State>>,
    path: PathBuf,
    epoch: Arc<AtomicU64>,
) {
    let mut cache = LoudnessAnalysisCache::default();
    if let Ok(JsonFileLoadResult::Loaded(v) | JsonFileLoadResult::Recovered { value: v, .. }) =
        load_json_file_with_backup(&path, CACHE, |v: &Value| v["version"] == 1)
        && let Ok(text) = serde_json::to_string(&v)
    {
        let _ = cache.import_json(&text);
    }
    while let Ok(work) = rx.recv() {
        match work {
            Work::Stop => return,
            Work::Clear(reply) => {
                cache.clear();
                let res = try_clear_json_file_artifacts(&path).map_err(CoreError::from);
                let _ = reply.send(res);
            }
            Work::Analyze(expected_gen) => {
                if epoch.load(Ordering::Acquire) != expected_gen {
                    continue;
                }
                let Some((k, p, job_gen)) = st.lock().pending.take() else {
                    continue;
                };
                if epoch.load(Ordering::Acquire) != job_gen {
                    continue;
                }
                let result = (|| -> Result<Measurement, &'static str> {
                    let physical = k
                        .source
                        .split_once("?area=")
                        .map_or(k.source.as_str(), |(v, _)| v);
                    let meta = fs::metadata(physical).map_err(|_| "fallback")?;
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .ok_or("fallback")?;
                    let cue = k.start.map(|s| CueRange {
                        start_ms: (s * 1000.).round() as u64,
                        end_ms: k.end.map(|e| (e * 1000.).round() as u64),
                    });
                    let key = build_loudness_cache_key(&LoudnessCacheKeyInput {
                        path: &k.source,
                        mtime_ms: mtime.as_millis() as i64,
                        file_size: meta.len(),
                        cue_range: cue.as_ref(),
                        sub_track: k.sub.as_deref(),
                        algorithm_version: current_loudness_algorithm_version(),
                    });
                    if let Some(m) = cache.get(&key) {
                        return Ok(m.clone());
                    }
                    let task = AnalysisTask::Loudness {
                        source: k.source.clone(),
                        options: LoudnessAnalysisOptions {
                            start_seconds: k.start,
                            end_seconds: k.end,
                            ..Default::default()
                        },
                    };
                    let rx = p
                        .submit(AnalysisPriority::Normal, task, None)
                        .map_err(|_| "unavailable")?;
                    let AnalysisOutput::Loudness(m) = rx
                        .recv()
                        .map_err(|_| "unavailable")?
                        .map_err(|_| "unavailable")?
                    else {
                        return Err("unavailable");
                    };
                    if !m.is_valid_measurement() {
                        return Err("unavailable");
                    }
                    if epoch.load(Ordering::Acquire) != job_gen {
                        return Err("");
                    }
                    cache.put(key, m.clone());
                    if let Ok(encoded) = cache.export_json()
                        && let Ok(v) = serde_json::from_str::<Value>(&encoded)
                        && let Err(e) =
                            write_json_value_atomic(&path, &v, CACHE, |v| v["version"] == 1)
                    {
                        tracing::warn!("Loudnorm 缓存落盘失败：{e}")
                    }
                    Ok(m)
                })();
                if epoch.load(Ordering::Acquire) != job_gen {
                    continue;
                }
                let mut s = st.lock();
                if s.key.as_ref() == Some(&k) {
                    match result {
                        Ok(m) => s.value = Some(m),
                        Err(status) => s.status = status,
                    }
                }
            }
        }
    }
}
