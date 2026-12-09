//! General diagnostic bundles. Audio-only exports remain in `audio_diagnostics`.
use crate::{CoreError, CoreResult, TwilightRuntime, audio_diagnostics::redact};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashSet, VecDeque},
    fs::{self, File},
    future::Future,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_LINE: usize = 64 * 1024;
const SORT_CHUNK: usize = 2 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 256 * 1024 * 1024;
const MAX_LEGACY_BYTES: u64 = 32 * 1024 * 1024;
static EXPORTING: AtomicBool = AtomicBool::new(false);
static MARKER_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
static INSTANCE: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
fn failure(e: impl std::fmt::Display) -> CoreError {
    CoreError::invalid_arg(e)
}
fn safe_error(e: impl std::fmt::Display) -> Value {
    redact(json!(e.to_string()), "error")
}
fn timestamp(value: &Value) -> Option<String> {
    let parsed = if let Some(s) = value.as_str() {
        DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.with_timezone(&Utc))
            .or_else(|| {
                s.parse::<i64>()
                    .ok()
                    .and_then(DateTime::from_timestamp_millis)
            })
    } else {
        value.as_i64().and_then(DateTime::from_timestamp_millis)
    }?;
    Some(parsed.to_rfc3339_opts(SecondsFormat::Millis, true))
}

/// The same retained logs shown by Settings and the Rhine workspace.
pub fn status(data_dir: &Path) -> Value {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut last = None;
    let mut errors = Vec::new();
    for entry in walkdir::WalkDir::new(data_dir.join("logs")).follow_links(false) {
        match entry {
            Ok(e) if e.file_type().is_file() => match e.metadata() {
                Ok(m) => {
                    bytes = bytes.saturating_add(m.len());
                    files += 1;
                    if let Ok(t) = m.modified() {
                        last = Some(last.map_or(t, |previous| std::cmp::max(previous, t)));
                    }
                }
                Err(e) => errors.push(safe_error(e)),
            },
            Err(e)
                if e.io_error()
                    .is_some_and(|e| e.kind() != std::io::ErrorKind::NotFound) =>
            {
                errors.push(safe_error(e))
            }
            _ => {}
        }
    }
    json!({"bytes":bytes,"files":files,"droppedEvents":0,"lastWriteAt":last.map(|t|DateTime::<Utc>::from(t).to_rfc3339_opts(SecondsFormat::Millis,true)),"error":if errors.is_empty(){Value::Null}else{json!(errors)}})
}

fn append_event(data_dir: &Path, event: &str, details: Value, level: &str) -> CoreResult<()> {
    let _guard = MARKER_LOCK.lock();
    let logs = data_dir.join("logs");
    fs::create_dir_all(&logs)?;
    let path = logs.join("problem-markers.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 4 * 1024 * 1024) {
        let previous = logs.join("problem-markers.log.1");
        if previous.exists() {
            fs::remove_file(&previous)?;
        }
        fs::rename(&path, previous)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let event = redact(
        json!({"schemaVersion":1,"eventId":uuid::Uuid::new_v4().to_string(),"timestamp":now(),"processRole":"main","processId":std::process::id(),"processInstanceId":&*INSTANCE,"module":"diagnostics","event":event,"level":level,"details":details}),
        "",
    );
    writeln!(file, "{event}")?;
    file.sync_data()?;
    Ok(())
}
async fn capture(name: &str, work: impl Future<Output = CoreResult<Value>>) -> Value {
    let start = Instant::now();
    let mut result = json!({"name":name,"collectedAt":now()});
    match tokio::time::timeout(Duration::from_secs(2), work).await {
        Ok(Ok(value)) => {
            result["status"] = json!("ok");
            result["value"] = redact(value, "");
        }
        Ok(Err(error)) => {
            result["status"] = json!("failed");
            result["error"] = safe_error(error);
        }
        Err(_) => result["status"] = json!("timeout"),
    }
    result["durationMs"] = json!(start.elapsed().as_millis());
    result
}
async fn blocking(work: impl FnOnce() -> CoreResult<Value> + Send + 'static) -> CoreResult<Value> {
    tokio::task::spawn_blocking(work).await.map_err(failure)?
}
async fn marker_context(rt: &Arc<TwilightRuntime>) -> Value {
    let app = rt.app().clone();
    let (audio, workers) = tokio::join!(
        capture(
            "audio",
            blocking(move || crate::audio_diagnostics::collect(&app))
        ),
        capture("inFlight", async {
            Ok(json!(rt.plugin_manager().worker_diagnostics(None).await))
        }),
    );
    json!({"audio":audio,"inFlight":workers})
}
fn retain_marker_audio(data: &Path, context: &mut Value) -> CoreResult<()> {
    let events = context["audio"]["value"]
        .as_object_mut()
        .and_then(|v| v.remove("events"));
    let Some(Value::Array(events)) = events else {
        return Ok(());
    };
    let _guard = MARKER_LOCK.lock();
    let dir = data.join("logs");
    fs::create_dir_all(&dir)?;
    let path = dir.join("problem-audio.jsonl");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
        let previous = dir.join("problem-audio.previous.jsonl");
        if previous.exists() {
            fs::remove_file(&previous)?;
        }
        fs::rename(&path, previous)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for event in events {
        let line = redact(event, "").to_string();
        if line.len() < MAX_LINE {
            writeln!(file, "{line}")?;
        }
    }
    file.sync_data()?;
    Ok(())
}
/// Mark now, retain the requested two-minute lead-in in the existing journal, and
/// append a second snapshot after thirty seconds while this application stays open.
pub async fn mark_problem(rt: Arc<TwilightRuntime>, note: String) -> CoreResult<Value> {
    if note.encode_utf16().count() > 1024 {
        return Err(failure(crate::i18n::pick(
            rt.app().resolved_locale(),
            "问题说明不能超过 1024 个字符",
            "Problem description cannot exceed 1024 characters",
        )));
    }
    let marker_id = uuid::Uuid::new_v4().to_string();
    let mut context = marker_context(&rt).await;
    let data = rt.app().paths().data_dir.clone();
    let id = marker_id.clone();
    tokio::task::spawn_blocking(move || {
        retain_marker_audio(&data,&mut context)?;
        append_event(&data, "problem.marked", json!({"markerId":id,"note":note,"beforeSeconds":120,"afterSeconds":30,"audio":context["audio"],"inFlight":context["inFlight"]}), "warn")
    })
        .await
        .map_err(failure)??;
    let weak = Arc::downgrade(&rt);
    let id = marker_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        if let Some(rt) = weak.upgrade() {
            let mut context = marker_context(&rt).await;
            let data = rt.app().paths().data_dir.clone();
            let result = tokio::task::spawn_blocking(move || {
                retain_marker_audio(&data, &mut context)?;
                append_event(
                    &data,
                    "problem.context-complete",
                    json!({"markerId":id,"audio":context["audio"],"inFlight":context["inFlight"]}),
                    "info",
                )
            })
            .await;
            if let Err(error) = result.map_err(failure).and_then(|r| r) {
                tracing::warn!(%error,"could not retain problem context");
            }
        }
    });
    Ok(json!({"markerId":marker_id}))
}

fn build_identity() -> CoreResult<Value> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| failure("application directory unavailable"))?;
    let roots = [
        dir.join("resources/audio-engine"),
        dir.to_owned(),
        dir.parent().unwrap_or(dir).join("resources/audio-engine"),
    ];
    let mut out = json!({"available":false,"engineVersion":tae::engine_version()});
    for root in roots {
        let path = root.join("native-build-identities.json");
        if path.is_file() {
            out["build"] = serde_json::from_reader(File::open(path)?)?;
            out["available"] = true.into();
            break;
        }
    }
    if out["available"] == false {
        out["reason"] = "Packaged native-build-identities.json is unavailable".into();
    }
    Ok(out)
}
async fn snapshots(rt: &Arc<TwilightRuntime>) -> Vec<Value> {
    let settings_app = rt.app().clone();
    let core_app = rt.app().clone();
    let audio_app = rt.app().clone();
    let native_app = rt.app().clone();
    let (environment, settings, processes, core, audio, native, build, services) = tokio::join!(
        capture("environment", async {
            Ok(
                json!({"appName":"Twilight Echo GPUI","appVersion":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"cpuCount":std::thread::available_parallelism().ok().map(usize::from),"locale":rt.app().resolved_locale().tag(),"debugBuild":cfg!(debug_assertions)}),
            )
        }),
        capture(
            "settings",
            blocking(move || Ok(serde_json::to_value(settings_app.settings().snapshot())?))
        ),
        capture("processes", async {
            Ok(
                json!({"main":{"pid":std::process::id(),"instanceId":&*INSTANCE},"pluginWorkers":rt.plugin_manager().worker_diagnostics(None).await}),
            )
        }),
        capture(
            "core",
            blocking(move || {
                let p = core_app.playback().snapshot();
                let entry = |e: &twilight_db::queue::QueueEntryView| json!({"entryId":e.entry_id,"position":e.position,"originalPosition":e.original_position,"trackId":e.track_id,"hasLibraryTrack":e.track.is_some(),"hasSnapshot":e.snapshot_json.is_some()});
                let queue=p.window.as_ref().map(|w|json!({"queue":w.queue,"current":w.current.as_ref().map(&entry),"next":w.next.as_ref().map(&entry)}));
                Ok(
                    json!({"clock":p.clock,"volume":p.volume,"playMode":p.play_mode,"sleepTimer":p.sleep_timer,"queue":queue,"scan":core_app.scan_service().snapshot(),"audioRecovery":core_app.playback().audio_recovery_state()}),
                )
            })
        ),
        capture(
            "audio",
            blocking(move || crate::audio_diagnostics::collect(&audio_app))
        ),
        capture(
            "native.capabilities",
            blocking(move || if let Some(n) = native_app.playback().native() {
                Ok(serde_json::to_value(n.engine.capabilities()?)?)
            } else {
                Ok(json!({"available":false,"reason":"Native audio engine is not attached"}))
            })
        ),
        capture("native.identity", blocking(build_identity)),
        capture("services", async {
            let plugins=rt.list_plugins().await.into_iter().map(|p|json!({"id":p.manifest.id,"version":p.manifest.version,"enabled":p.enabled,"status":p.status,"error":p.error})).collect::<Vec<_>>();
            let remote=rt.remote_listener_snapshot().await.map(|r|json!({"running":true,"paired":r.paired,"fullControl":r.full_control,"clients":r.clients}));
            Ok(
                json!({"plugins":plugins,"providers":rt.list_providers().await,"downloads":rt.downloads().list().iter().map(|t|json!({"id":t.id,"status":t.status,"progress":t.progress,"error":t.error})).collect::<Vec<_>>(),"remote":remote}),
            )
        }),
    );
    vec![
        environment,
        settings,
        processes,
        core,
        audio,
        native,
        build,
        services,
    ]
}

struct ExportGuard;
impl Drop for ExportGuard {
    fn drop(&mut self) {
        EXPORTING.store(false, Ordering::Release);
    }
}
/// Export under the selected parent directory; a failed ZIP never replaces its destination.
pub async fn export(rt: Arc<TwilightRuntime>, chosen: PathBuf) -> CoreResult<PathBuf> {
    let locale = rt.app().resolved_locale();
    if EXPORTING.swap(true, Ordering::AcqRel) {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "诊断包正在导出",
                "Diagnostics bundle is currently exporting",
            )
            .into(),
        ));
    }
    let guard = ExportGuard;
    let snapshots = snapshots(&rt).await;
    let data = rt.app().paths().data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        write_bundle_for(&data, &chosen, snapshots, locale)?;
        Ok(chosen)
    })
    .await
    .map_err(failure)?
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Coverage {
    first: Option<String>,
    last: Option<String>,
    events: u64,
    invalid_lines: u64,
    duplicates: u64,
}
struct BoundedLines<R> {
    read: R,
    invalid: u64,
}
impl<R: BufRead> BoundedLines<R> {
    fn next(&mut self) -> std::io::Result<Option<String>> {
        loop {
            let mut line = Vec::new();
            let mut oversized = false;
            let mut any = false;
            loop {
                let buf = self.read.fill_buf()?;
                if buf.is_empty() {
                    if any {
                        self.invalid += 1;
                    }
                    return Ok(None);
                }
                any = true;
                let len = buf
                    .iter()
                    .position(|b| *b == b'\n')
                    .map(|p| p + 1)
                    .unwrap_or(buf.len());
                let ended = buf[len - 1] == b'\n';
                if !oversized {
                    if line.len() + len <= MAX_LINE {
                        line.extend_from_slice(&buf[..len]);
                    } else {
                        oversized = true;
                    }
                }
                self.read.consume(len);
                if ended {
                    break;
                }
            }
            if oversized {
                self.invalid += 1;
                continue;
            }
            match String::from_utf8(line) {
                Ok(s) if !s.trim().is_empty() => return Ok(Some(s)),
                Ok(_) => {}
                Err(_) => self.invalid += 1,
            }
        }
    }
}
#[derive(Clone)]
struct SortLine {
    time: String,
    id: String,
    priority: u8,
    line: String,
}
fn event_line(mut raw: Value, origin: &str, index: u64, legacy_time: &str) -> Option<SortLine> {
    if !raw.is_object() {
        return None;
    }
    if raw["event"].is_null() && raw["kind"] == "user-problem-marker" {
        raw["event"] = "problem.marked".into();
        raw["details"] = json!({"note":raw["note"],"beforeSeconds":120,"afterSeconds":30});
    }
    let event = raw["event"].as_str()?.to_owned();
    let native_sequence = raw["nativeSequence"]
        .as_u64()
        .or(raw["details"]["engineSequence"].as_u64())
        .or_else(|| {
            (raw["details"]["source"] == "engine")
                .then(|| raw["sequence"].as_u64())
                .flatten()
        });
    let native_time = if raw["nativeSequence"].is_number() || raw["details"]["source"] == "engine" {
        timestamp(&raw["timestamp"])
    } else {
        timestamp(&raw["details"]["engineTimestamp"])
    };
    let time = native_time
        .clone()
        .or_else(|| timestamp(&raw["timestamp"]))?;
    let id = if let Some((sequence, time)) = native_sequence.filter(|n| *n > 0).zip(native_time) {
        format!("engine:{time}:{sequence}:{event}")
    } else {
        raw["eventId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{origin}:{legacy_time}:{index}"))
    };
    let id = if id.len() <= 160
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
    {
        id
    } else {
        format!("{:x}", Sha256::digest(id.as_bytes()))
    };
    let priority = if raw["processRole"] == "native" { 0 } else { 1 };
    raw["timestamp"] = time.clone().into();
    raw["eventId"] = id.clone().into();
    if raw["module"].is_null() {
        raw["module"] = origin.into();
    }
    Some(SortLine {
        time,
        id,
        priority,
        line: redact(raw, "").to_string(),
    })
}
fn write_chunk(
    staging: &Path,
    chunk: &mut Vec<SortLine>,
    chunks: &mut Vec<PathBuf>,
) -> CoreResult<()> {
    if chunk.is_empty() {
        return Ok(());
    }
    chunk.sort_by(|a, b| (&a.time, &a.id, a.priority).cmp(&(&b.time, &b.id, b.priority)));
    let path = staging.join(format!("sort-{}.jsonl", chunks.len()));
    let mut file = BufWriter::new(File::create(&path)?);
    for line in chunk.drain(..) {
        writeln!(file, "{}", line.line)?;
    }
    file.flush()?;
    chunks.push(path);
    Ok(())
}
fn json_file(path: &Path, value: &impl serde::Serialize) -> CoreResult<()> {
    let mut f = BufWriter::new(File::create(path)?);
    serde_json::to_writer_pretty(&mut f, value)?;
    writeln!(f)?;
    f.flush()?;
    Ok(())
}
fn legacy_event(line: &str, fallback: &str) -> Value {
    let (time, remaining) = line
        .strip_prefix('[')
        .and_then(|l| l.split_once(']'))
        .and_then(|(time, remaining)| {
            timestamp(&json!(time)).map(|time| (time, remaining.trim_start()))
        })
        .unwrap_or_else(|| (fallback.into(), line));
    let level = remaining
        .strip_prefix('[')
        .and_then(|l| l.split_once(']'))
        .map(|(l, _)| l.to_ascii_lowercase())
        .filter(|l| {
            matches!(
                l.as_str(),
                "debug" | "info" | "warn" | "warning" | "error" | "fatal"
            )
        })
        .unwrap_or_else(|| "info".into());
    static EVENT_ID: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\[eventId=([\w.:-]+)\]").unwrap());
    let mut value = json!({"timestamp":time,"event":"legacy.output","level":level,"module":"plugin","details":{"message":line.trim_end()}});
    if let Some(id) = EVENT_ID.captures(line).and_then(|c| c.get(1)) {
        value["eventId"] = id.as_str().into();
    }
    value
}
#[cfg_attr(not(test), allow(dead_code))]
fn write_bundle(data: &Path, destination: &Path, snapshots: Vec<Value>) -> CoreResult<Value> {
    write_bundle_for(data, destination, snapshots, crate::i18n::AppLocale::ZhCn)
}
fn write_bundle_for(
    data: &Path,
    destination: &Path,
    snapshots: Vec<Value>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    let snapshots = snapshots
        .into_iter()
        .map(|s| redact(s, ""))
        .collect::<Vec<_>>();
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::Builder::new()
        .prefix(".twilight-diagnostics-")
        .tempdir_in(parent)?;
    let root = staging.path();
    fs::create_dir(root.join("logs"))?;
    let generated = now();
    let mut coverage = Coverage::default();
    let mut missing = Vec::<String>::new();
    let mut files = Vec::<String>::new();
    let mut sources = Vec::new();
    let mut retained_bytes = 0u64;
    let mut legacy_bytes = 0u64;
    let mut legacy_count = 0;
    for entry in walkdir::WalkDir::new(data.join("logs"))
        .follow_links(false)
        .sort_by_file_name()
    {
        match entry {
            Ok(e) if e.file_type().is_file() => {
                let name = e.file_name().to_string_lossy();
                if !(name.ends_with(".log") || name.ends_with(".jsonl") || name.ends_with(".log.1"))
                {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(MAX_LOG_BYTES + 1);
                let legacy = e.path().components().any(|c| c.as_os_str() == "plugins");
                if legacy
                    && (legacy_count >= 32
                        || size > 8 * 1024 * 1024
                        || legacy_bytes + size > MAX_LEGACY_BYTES)
                {
                    missing.push("plugin log: legacy size limit".into());
                    continue;
                }
                if sources.len() >= 4096 || retained_bytes + size > MAX_LOG_BYTES {
                    missing.push("journal: retention export limit".into());
                    continue;
                }
                if legacy {
                    legacy_count += 1;
                    legacy_bytes += size;
                }
                retained_bytes += size;
                sources.push((e.path().to_owned(), legacy));
            }
            Err(e)
                if e.io_error()
                    .is_some_and(|e| e.kind() != std::io::ErrorKind::NotFound) =>
            {
                missing.push(format!("journal: {}", safe_error(e)))
            }
            _ => {}
        }
    }
    for name in ["audio-recovery.previous.jsonl", "audio-recovery.jsonl"] {
        let path = data.join(name);
        match fs::metadata(&path) {
            Ok(m) if m.len() <= 8 * 1024 * 1024 => sources.push((path, false)),
            Ok(_) => missing.push(format!("{name}: size limit")),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                missing.push(format!("{name}: unavailable"))
            }
            _ => {}
        }
    }
    let mut chunk = Vec::new();
    let mut chunks = Vec::new();
    let mut chunk_bytes = 0;
    let mut push = |entry: SortLine, writer: &mut BufWriter<File>| -> CoreResult<()> {
        writeln!(writer, "{}", entry.line)?;
        chunk_bytes += entry.line.len();
        chunk.push(entry);
        if chunk_bytes >= SORT_CHUNK {
            write_chunk(root, &mut chunk, &mut chunks)?;
            chunk_bytes = 0;
        }
        Ok(())
    };
    for (index, (source, legacy)) in sources.into_iter().enumerate() {
        let name = format!("logs/journal-{index:04}.jsonl");
        let input = match File::open(&source) {
            Ok(f) => f,
            Err(e) => {
                missing.push(format!("{name}: {}", safe_error(e)));
                continue;
            }
        };
        let source_time = input
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .map(|t| DateTime::<Utc>::from(t).to_rfc3339_opts(SecondsFormat::Millis, true))
            .unwrap_or_else(|| generated.clone());
        let length = input.metadata()?.len().min(MAX_LOG_BYTES);
        let mut reader = BoundedLines {
            read: BufReader::new(input.take(length)),
            invalid: 0,
        };
        let mut writer = BufWriter::new(File::create(root.join(&name))?);
        let mut ordinal = 0;
        while let Some(line) = reader.next()? {
            ordinal += 1;
            let raw = match serde_json::from_str::<Value>(&line) {
                Ok(v) => v,
                Err(_) if legacy => legacy_event(&line, &source_time),
                Err(_) => {
                    coverage.invalid_lines += 1;
                    continue;
                }
            };
            if let Some(entry) =
                event_line(raw, &format!("journal-{index:04}"), ordinal, &source_time)
            {
                push(entry, &mut writer)?;
            } else {
                coverage.invalid_lines += 1;
            }
        }
        coverage.invalid_lines += reader.invalid;
        writer.flush()?;
        files.push(name);
    }
    let memory = snapshots
        .iter()
        .find(|s| s["name"] == "audio")
        .and_then(|s| s["value"]["events"].as_array());
    if let Some(events) = memory {
        let name = "logs/native-snapshot.jsonl";
        let mut writer = BufWriter::new(File::create(root.join(name))?);
        for (index, event) in events.iter().enumerate() {
            if let Some(entry) = event_line(event.clone(), "audio", index as u64, &generated) {
                push(entry, &mut writer)?;
            } else {
                coverage.invalid_lines += 1;
            }
        }
        writer.flush()?;
        files.push(name.into());
    }
    drop(push);
    write_chunk(root, &mut chunk, &mut chunks)?;
    let mut readers = chunks
        .into_iter()
        .map(|p| File::open(p).map(|f| BufReader::new(f).lines()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut heap = BinaryHeap::new();
    fn advance(
        index: usize,
        readers: &mut [std::io::Lines<BufReader<File>>],
        heap: &mut BinaryHeap<Reverse<(String, String, u8, usize, String)>>,
    ) -> CoreResult<()> {
        if let Some(line) = readers[index].next() {
            let line = line?;
            let v: Value = serde_json::from_str(&line)?;
            heap.push(Reverse((
                v["timestamp"].as_str().unwrap_or_default().into(),
                v["eventId"].as_str().unwrap_or_default().into(),
                if v["processRole"] == "native" { 0 } else { 1 },
                index,
                line,
            )));
        }
        Ok(())
    }
    for index in 0..readers.len() {
        advance(index, &mut readers, &mut heap)?;
    }
    let mut timeline = BufWriter::new(File::create(root.join("timeline.jsonl"))?);
    let mut seen = HashSet::new();
    let mut order = VecDeque::new();
    let mut markers = VecDeque::new();
    let mut notable = VecDeque::new();
    while let Some(Reverse((time, id, _, index, line))) = heap.pop() {
        if seen.insert(id.clone()) {
            order.push_back(id);
            if order.len() > 10000
                && let Some(old) = order.pop_front()
            {
                seen.remove(&old);
            }
            writeln!(timeline, "{line}")?;
            coverage.events += 1;
            if coverage.first.is_none() {
                coverage.first = Some(time.clone());
            }
            coverage.last = Some(time);
            let event: Value = serde_json::from_str(&line)?;
            if event["event"] == "problem.marked"
                || event["event"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("incident."))
            {
                markers.push_back(event.clone());
                if markers.len() > 256 {
                    markers.pop_front();
                }
            }
            if matches!(
                event["level"].as_str(),
                Some("warn" | "warning" | "error" | "fatal")
            ) || event["event"]
                .as_str()
                .is_some_and(|s| s.contains("problem"))
            {
                notable.push_back(format!(
                    "- {} [{}] {} / {}",
                    event["timestamp"].as_str().unwrap_or_default(),
                    event["level"].as_str().unwrap_or_default(),
                    event["module"].as_str().unwrap_or_default(),
                    event["event"].as_str().unwrap_or_default()
                ));
                if notable.len() > 80 {
                    notable.pop_front();
                }
            }
        } else {
            coverage.duplicates += 1;
        }
        advance(index, &mut readers, &mut heap)?;
    }
    timeline.flush()?;
    files.push("timeline.jsonl".into());
    json_file(&root.join("markers.json"), &markers)?;
    files.push("markers.json".into());
    json_file(&root.join("snapshots.json"), &snapshots)?;
    files.push("snapshots.json".into());
    let failures = snapshots
        .iter()
        .filter(|s| s["status"] != "ok")
        .cloned()
        .collect::<Vec<_>>();
    for s in &snapshots {
        if s["status"] != "ok" || s["value"]["available"] == false {
            missing.push(format!(
                "{}: {}",
                s["name"].as_str().unwrap_or_default(),
                if s["status"] == "ok" {
                    "unavailable"
                } else {
                    s["status"].as_str().unwrap_or_default()
                }
            ));
        }
    }
    let status = status(data);
    let privacy = json!({"audioPayloadCaptured":false,"fullLocalPathsCaptured":false,"urlQueryCaptured":false,"credentialsCaptured":false});
    let none_label = crate::i18n::pick(locale, "无", "None");
    let report = match locale {
        crate::i18n::AppLocale::ZhCn => format!(
            "# Twilight Echo 诊断包\n\n生成时间：{generated}\n\n日志覆盖：{} → {}\n\n记录 {} 条事件；去重 {} 条；无效或截断记录 {} 条。\n\n## 采集状态\n\n{}\n\n缺失证据：{}\n\n## 最近的重要事件\n\n{}\n\n## 问题标记与时间窗\n\n在 timeline.jsonl 中查找 problem.marked；markerId 将其与 30 秒后的 problem.context-complete 关联。标记请求保留之前 120 秒和之后 30 秒的上下文；实际覆盖以本包时间范围为准。应用提前关闭或立即导出时，后续快照可能尚未产生。markers.json 汇总人工标记。\n\n## 使用\n\n先看事件时间线，再按 eventId、operationId、requestId 和 serviceGeneration 关联操作。snapshots.json 是导出时的相邻采样；采集失败不能当作服务正常。日志包含当前本地 journal、插件日志、保留的音频恢复记录及引擎环形日志；进程标准错误输出未落盘时不在包内。\n\n日志与快照已过滤认证字段、完整本地路径和歌曲地址，不包含音频内容。manifest.json 列出每个归档条目的字节数与 SHA-256。\n",
            coverage.first.as_deref().unwrap_or(none_label),
            coverage.last.as_deref().unwrap_or(none_label),
            coverage.events,
            coverage.duplicates,
            coverage.invalid_lines,
            snapshots
                .iter()
                .map(|s| format!(
                    "- {}：{}（{} ms）",
                    s["name"].as_str().unwrap_or_default(),
                    s["status"].as_str().unwrap_or_default(),
                    s["durationMs"]
                ))
                .collect::<Vec<_>>()
                .join("\n"),
            if missing.is_empty() {
                none_label.into()
            } else {
                missing.join("；")
            },
            if notable.is_empty() {
                "没有记录到重要事件。".into()
            } else {
                notable.into_iter().collect::<Vec<_>>().join("\n")
            }
        ),
        crate::i18n::AppLocale::EnUs => format!(
            "# Twilight Echo Diagnostics Bundle\n\nGenerated at: {generated}\n\nLog coverage: {} -> {}\n\nRecorded {} events; deduplicated {}; invalid or truncated lines: {}.\n\n## Collection Status\n\n{}\n\nMissing evidence: {}\n\n## Recent Notable Events\n\n{}\n\n## Problem Markers & Time Window\n\nLook up problem.marked in timeline.jsonl and match markerId to problem.context-complete 30 seconds later. Marker requests retain 120 seconds before and 30 seconds after; actual coverage depends on this bundle's time span. If the app exits early or exports immediately, follow-up snapshots may not yet exist. markers.json summarizes manual markers.\n\n## Usage\n\nInspect timeline.jsonl first, then correlate operations by eventId, operationId, requestId, and serviceGeneration. snapshots.json captures adjacent state at export time; a collection failure does not mean the service is healthy. Logs include the current local journal, plugin logs, retained audio recovery records, and engine ring logs; unpersisted process stderr is not included.\n\nLogs and snapshots redact credentials, full local paths, and track URLs, and contain no audio data. manifest.json lists byte sizes and SHA-256 hashes for every archive entry.\n",
            coverage.first.as_deref().unwrap_or(none_label),
            coverage.last.as_deref().unwrap_or(none_label),
            coverage.events,
            coverage.duplicates,
            coverage.invalid_lines,
            snapshots
                .iter()
                .map(|s| format!(
                    "- {}: {} ({} ms)",
                    s["name"].as_str().unwrap_or_default(),
                    s["status"].as_str().unwrap_or_default(),
                    s["durationMs"]
                ))
                .collect::<Vec<_>>()
                .join("\n"),
            if missing.is_empty() {
                none_label.into()
            } else {
                missing.join("; ")
            },
            if notable.is_empty() {
                "No notable events recorded.".into()
            } else {
                notable.into_iter().collect::<Vec<_>>().join("\n")
            }
        ),
    };
    fs::write(root.join("README.md"), report)?;
    files.push("README.md".into());
    let mut hashes = Vec::new();
    for name in &files {
        let mut file = File::open(root.join(name))?;
        let mut digest = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut bytes = 0;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
            bytes += n;
        }
        hashes.push(json!({"name":name,"bytes":bytes,"sha256":format!("{:x}",digest.finalize())}));
    }
    let manifest = json!({"schemaVersion":1,"generatedAt":generated,"coverage":coverage,"status":status,"missing":missing,"snapshotFailures":failures,"files":hashes,"privacy":privacy});
    json_file(&root.join("manifest.json"), &manifest)?;
    files.push("manifest.json".into());
    let mut partial = tempfile::Builder::new()
        .prefix(".TwilightEcho-diagnostics-")
        .suffix(".partial")
        .tempfile_in(parent)?;
    {
        let mut zip = zip::ZipWriter::new(partial.as_file_mut());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for name in files {
            zip.start_file(&name, options).map_err(failure)?;
            std::io::copy(&mut File::open(root.join(name))?, &mut zip)?;
        }
        zip.finish().map_err(failure)?;
    }
    partial.as_file().sync_all()?;
    partial
        .persist(destination)
        .map_err(|e| CoreError::Io(e.error))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read_zip(zip: &mut zip::ZipArchive<File>, name: &str) -> String {
        let mut text = String::new();
        zip.by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }
    #[test]
    fn archive_sorts_deduplicates_redacts_and_reports_missing_evidence() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        fs::create_dir_all(data.join("logs/plugins")).unwrap();
        let rows = [
            json!({"timestamp":"2026-11-26T03:02:00.000Z","event":"request.failed","eventId":"last","level":"error","details":{"message":"Bearer hidden-bearer password=hidden-pass /private/hidden-track.flac","apiKey":"hidden-api","privateKey":{"bytes":"hidden-key"},"endpoint":"https://listener:password@private.example/song?token=hidden-url"}}),
            json!({"timestamp":"2026-11-26T03:01:00.000Z","event":"problem.marked","eventId":"first","details":{"markerId":"fixture-marker","note":"fixture issue","beforeSeconds":120,"afterSeconds":30}}),
            json!({"timestamp":"2026-11-26T03:01:04.000Z","event":"output.recovered","eventId":"old-audio","details":{"engineSequence":7,"engineTimestamp":"2026-11-26T03:01:02.000Z"}}),
        ];
        let mut file = File::create(data.join("logs/events.jsonl")).unwrap();
        for row in rows {
            writeln!(file, "{row}").unwrap();
        }
        writeln!(file, "not json").unwrap();
        writeln!(file, "[]").unwrap();
        writeln!(file, "{}", "x".repeat(MAX_LINE + 1)).unwrap();
        write!(file, "unfinished").unwrap();
        drop(file);
        fs::write(
            data.join("logs/plugins/fixture.log"),
            "[2026-11-26T03:01:03.123Z] [ERROR] authToken=hidden-plugin\n",
        )
        .unwrap();
        let snapshot = vec![
            json!({"name":"audio","status":"ok","durationMs":1,"value":{"events":[{"timestamp":"2026-11-26T03:01:02.000Z","event":"output.recovered","nativeSequence":7,"processRole":"native","details":{"count":1}}]}}),
            json!({"name":"slow","status":"timeout","durationMs":2000}),
        ];
        let destination = temp.path().join("result.zip");
        let manifest = write_bundle(&data, &destination, snapshot).unwrap();
        assert_eq!(manifest["coverage"]["invalidLines"], 4);
        assert_eq!(manifest["coverage"]["duplicates"], 1);
        assert_eq!(manifest["snapshotFailures"][0]["name"], "slow");
        let mut zip = zip::ZipArchive::new(File::open(destination).unwrap()).unwrap();
        let timeline = read_zip(&mut zip, "timeline.jsonl");
        let entries = timeline
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert!(
            entries
                .windows(2)
                .all(|p| p[0]["timestamp"].as_str() <= p[1]["timestamp"].as_str())
        );
        let native = entries
            .iter()
            .find(|v| v["event"] == "output.recovered")
            .unwrap();
        assert_eq!(native["processRole"], "native");
        assert_eq!(native["details"]["count"], 1);
        let plugin = entries
            .iter()
            .find(|v| v["event"] == "legacy.output")
            .unwrap();
        assert_eq!(plugin["timestamp"], "2026-11-26T03:01:03.123Z");
        assert_eq!(plugin["level"], "error");
        assert_eq!(
            serde_json::from_str::<Value>(&read_zip(&mut zip, "markers.json")).unwrap()[0]["details"]
                ["markerId"],
            "fixture-marker"
        );
        for i in 0..zip.len() {
            let mut text = String::new();
            zip.by_index(i).unwrap().read_to_string(&mut text).unwrap();
            for secret in [
                "hidden-bearer",
                "hidden-pass",
                "hidden-track",
                "hidden-api",
                "hidden-key",
                "hidden-url",
                "hidden-plugin",
                "private.example",
            ] {
                assert!(!text.contains(secret), "leaked {secret}");
            }
        }
        for item in manifest["files"].as_array().unwrap() {
            let name = item["name"].as_str().unwrap();
            let bytes = read_zip(&mut zip, name).into_bytes();
            assert_eq!(item["bytes"], bytes.len());
            assert_eq!(item["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        }
        assert!(read_zip(&mut zip, "README.md").contains("30 秒"));
        assert!(
            fs::read_dir(temp.path())
                .unwrap()
                .filter_map(Result::ok)
                .all(
                    |e| !e.file_name().to_string_lossy().starts_with(".twilight")
                        && !e.file_name().to_string_lossy().ends_with(".partial")
                )
        );
    }
    #[test]
    fn failed_commit_preserves_existing_destination_and_cleans_staging() {
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().join("existing.zip");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep"), "original").unwrap();
        assert!(write_bundle(&temp.path().join("profile"), &destination, vec![]).is_err());
        assert_eq!(
            fs::read_to_string(destination.join("keep")).unwrap(),
            "original"
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
    #[tokio::test]
    async fn marker_returns_identity_and_retains_bounded_sanitized_context() {
        let temp = tempfile::tempdir().unwrap();
        let rt = TwilightRuntime::new(crate::TwilightRuntimeConfig::isolated(temp.path(), None))
            .unwrap();
        let result = mark_problem(
            rt.clone(),
            "password=marker-secret C:/Private/track.flac".into(),
        )
        .await
        .unwrap();
        assert!(uuid::Uuid::parse_str(result["markerId"].as_str().unwrap()).is_ok());
        let text =
            fs::read_to_string(rt.app().paths().data_dir.join("logs/problem-markers.log")).unwrap();
        let entry: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(entry["event"], "problem.marked");
        assert_eq!(entry["details"]["markerId"], result["markerId"]);
        assert_eq!(entry["details"]["beforeSeconds"], 120);
        assert_eq!(entry["details"]["afterSeconds"], 30);
        assert!(!text.contains("marker-secret"));
        assert!(!text.contains("Private"));
        assert!(entry["details"]["audio"]["value"].get("events").is_none());
        assert!(
            status(&rt.app().paths().data_dir)["bytes"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert!(mark_problem(rt.clone(), "😀".repeat(513)).await.is_err());
        rt.shutdown_async().await.unwrap();
    }
    #[tokio::test]
    async fn collector_failures_remain_distinct_from_empty_success() {
        assert_eq!(
            capture("failed", async { Err(failure("network password=secret")) }).await["status"],
            "failed"
        );
        assert_eq!(
            capture("empty", async { Ok(Value::Null) }).await["status"],
            "ok"
        );
    }
}
