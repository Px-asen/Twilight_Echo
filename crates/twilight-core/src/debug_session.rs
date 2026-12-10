//! Timed debug session recorder, retention manager, and debug bundle exporter
//! (`debugSession.ts` & `bundle.ts` parity).

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::audio_diagnostics::redact_with_options;
use crate::{CoreError, CoreResult, TwilightRuntime};

pub const DEBUG_BUDGET: u64 = 1024 * 1024 * 1024;
pub const DEBUG_RETENTION_SECS: i64 = 7 * 86_400;
pub const MAX_SESSION_WARNINGS: usize = 64;
pub const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_SESSION_DUMPS: usize = 3;
const MAX_WRITER_BYTES: u64 = 512 * 1024 * 1024;
const MAX_LINE: usize = 64 * 1024;
const SORT_CHUNK: usize = 2 * 1024 * 1024;

static DEBUG_EXPORTING: AtomicBool = AtomicBool::new(false);

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn is_valid_uuid(id: &str) -> bool {
    id.len() == 36
        && uuid::Uuid::parse_str(id).is_ok()
        && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn failure(e: impl std::fmt::Display) -> CoreError {
    CoreError::invalid_arg(e)
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_data()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DebugSessionState {
    Active,
    RestartRequired,
    Stopping,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugCollectorStatus {
    pub process_id: u32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugCrashStatus {
    pub main: String,
    pub native: String,
    pub dumps: usize,
    pub dump_bytes: u64,
    #[serde(default)]
    pub collectors: Vec<DebugCollectorStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugPendingExport {
    pub destination: String,
    pub include_crashes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugProcessEvidence {
    pub role: String,
    pub process_id: Option<u32>,
    pub alive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug_session_id: Option<String>,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugSessionStatus {
    pub id: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub state: DebugSessionState,
    pub capture_crashes: bool,
    pub directory: String,
    pub bytes: u64,
    pub max_total_bytes: u64,
    pub dropped_events: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crashes: Option<DebugCrashStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_export: Option<DebugPendingExport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<DebugProcessEvidence>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticFileEntry {
    pub name: String,
    pub bytes: u64,
}

/// Recursively collects regular non-`.tmp` files under `directory` (skipping symlinks).
pub fn diagnostic_files(directory: &Path) -> CoreResult<Vec<DiagnosticFileEntry>> {
    let mut files = Vec::new();
    collect_files_recursive(directory, "", &mut files)?;
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

fn collect_files_recursive(
    root: &Path,
    prefix: &str,
    out: &mut Vec<DiagnosticFileEntry>,
) -> CoreResult<()> {
    let dir = if prefix.is_empty() {
        root.to_path_buf()
    } else {
        root.join(prefix)
    };
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str.ends_with(".tmp") {
            continue;
        }
        let rel = if prefix.is_empty() {
            name_str.into_owned()
        } else {
            format!("{prefix}/{name_str}")
        };
        if ft.is_dir() {
            collect_files_recursive(root, &rel, out)?;
        } else if ft.is_file() {
            match entry.metadata() {
                Ok(m) => out.push(DiagnosticFileEntry {
                    name: rel,
                    bytes: m.len(),
                }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}

/// One desktop-owned debug session controller, persisting `current.json` + `<uuid>/session.json`.
pub struct DebugSessionController {
    root: PathBuf,
    pointer: PathBuf,
    session: Option<DebugSessionStatus>,
    capacity_reached: bool,
    writer_bytes: u64,
    instance_id: String,
    sequence: u64,
    last_writer_error: Option<String>,
    locale: crate::i18n::AppLocale,
}

impl DebugSessionController {
    pub fn new(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        let pointer = root.join("current.json");
        let mut ctrl = Self {
            root,
            pointer,
            session: None,
            capacity_reached: false,
            writer_bytes: 0,
            instance_id: uuid::Uuid::new_v4().to_string(),
            sequence: 0,
            last_writer_error: None,
            locale: crate::i18n::AppLocale::ZhCn,
        };
        if let Ok(raw) = fs::read_to_string(&ctrl.pointer)
            && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
            && let Some(id) = parsed["id"].as_str()
            && is_valid_uuid(id)
            && let Ok(loaded) = ctrl.load(id)
        {
            ctrl.session = Some(loaded);
        }
        ctrl
    }

    pub fn set_locale(&mut self, locale: crate::i18n::AppLocale) {
        self.locale = locale;
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn current(&self) -> Option<DebugSessionStatus> {
        self.session.clone()
    }

    pub fn is_capacity_reached(&self) -> bool {
        self.capacity_reached
    }

    pub fn get(&self, id: &str) -> CoreResult<DebugSessionStatus> {
        if let Some(ref cur) = self.session
            && cur.id == id
        {
            return Ok(cur.clone());
        }
        self.load(id)
    }

    fn load(&self, id: &str) -> CoreResult<DebugSessionStatus> {
        if !is_valid_uuid(id) {
            return Err(failure("Invalid debug session identifier"));
        }
        let directory = self.root.join(id);
        let raw = fs::read_to_string(directory.join("session.json"))?;
        let mut value: DebugSessionStatus = serde_json::from_str(&raw)?;
        if value.id != id {
            return Err(failure("Invalid debug session state"));
        }
        value.directory = directory.to_string_lossy().into_owned();
        Ok(value)
    }

    fn save(&self) -> CoreResult<()> {
        let Some(ref session) = self.session else {
            return Ok(());
        };
        let dir = Path::new(&session.directory);
        fs::create_dir_all(dir)?;
        let session_bytes = serde_json::to_vec_pretty(session)?;
        write_atomic_bytes(&dir.join("session.json"), &session_bytes)?;
        let ptr_bytes = serde_json::to_vec(&json!({ "id": session.id }))?;
        write_atomic_bytes(&self.pointer, &ptr_bytes)?;
        Ok(())
    }

    /// Called at application startup before spawning native audio/plugin child processes.
    pub fn boot(&mut self) -> Option<DebugSessionStatus> {
        let state = self.session.as_ref()?.state;
        match state {
            DebugSessionState::Stopping => {
                if let Some(ref mut s) = self.session {
                    s.state = DebugSessionState::Ended;
                    s.ended_at = Some(now_rfc3339());
                    if let Some(ref mut c) = s.crashes
                        && c.main != "failed"
                    {
                        c.main = "stopped".into();
                    }
                }
                let _ = self.save();
            }
            DebugSessionState::Active | DebugSessionState::RestartRequired => {
                if let Some(ref mut s) = self.session {
                    s.state = DebugSessionState::Active;
                }
                self.activate();
                let _ = self.save();
            }
            DebugSessionState::Ended => {}
        }
        self.current()
    }

    fn activate(&mut self) {
        let Some(ref s) = self.session else {
            return;
        };
        let logs_dir = Path::new(&s.directory).join("logs");
        let _ = fs::create_dir_all(&logs_dir);
        self.capacity_reached = Path::new(&s.directory).join("capacity-reached").exists();
        self.writer_bytes = fs::metadata(self.active_log_path(Path::new(&s.directory)))
            .map(|m| m.len())
            .unwrap_or(0);
    }

    fn active_log_path(&self, session_dir: &Path) -> PathBuf {
        session_dir
            .join("logs")
            .join(format!("app-{}-debug.active.jsonl", std::process::id()))
    }

    pub fn start(&mut self, capture_crashes: bool) -> CoreResult<DebugSessionStatus> {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.state != DebugSessionState::Ended)
        {
            return Err(failure(crate::i18n::pick(
                self.locale,
                "已有调试会话正在进行",
                "A debug session is already in progress",
            )));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let directory = self.root.join(&id);
        let native_kind = if cfg!(target_os = "windows") {
            "windows-helper"
        } else {
            "unsupported"
        };
        self.session = Some(DebugSessionStatus {
            id,
            started_at: now_rfc3339(),
            ended_at: None,
            state: if capture_crashes {
                DebugSessionState::RestartRequired
            } else {
                DebugSessionState::Active
            },
            capture_crashes,
            directory: directory.to_string_lossy().into_owned(),
            bytes: 0,
            max_total_bytes: DEBUG_BUDGET,
            dropped_events: 0,
            warnings: Vec::new(),
            crashes: Some(DebugCrashStatus {
                main: if capture_crashes {
                    "pending".into()
                } else {
                    "disabled".into()
                },
                native: native_kind.into(),
                dumps: 0,
                dump_bytes: 0,
                collectors: Vec::new(),
            }),
            pending_export: None,
            processes: None,
        });
        self.save()?;
        if !capture_crashes {
            self.activate();
        }
        Ok(self.current().expect("session just created"))
    }

    pub fn stop(&mut self) -> Option<DebugSessionStatus> {
        let current_state = self.session.as_ref()?.state;
        if matches!(
            current_state,
            DebugSessionState::Ended | DebugSessionState::Stopping
        ) {
            return self.current();
        }
        if let Some(ref mut s) = self.session {
            s.state = if s.capture_crashes && s.state == DebugSessionState::Active {
                DebugSessionState::Stopping
            } else {
                DebugSessionState::Ended
            };
            s.ended_at = Some(now_rfc3339());
        }
        let _ = self.save();
        self.current()
    }

    pub fn queue_export(&mut self, destination: &Path, include_crashes: bool) -> CoreResult<()> {
        let Some(ref mut s) = self.session else {
            return Err(failure("No debug session"));
        };
        s.pending_export = Some(DebugPendingExport {
            destination: destination.to_string_lossy().into_owned(),
            include_crashes,
            error: None,
        });
        self.save()
    }

    pub fn export_result(&mut self, error: Option<String>) {
        let Some(ref mut s) = self.session else {
            return;
        };
        if s.pending_export.is_none() {
            return;
        }
        if let Some(err) = error {
            if let Some(ref mut pending) = s.pending_export {
                pending.error = Some(err);
            }
        } else {
            s.pending_export = None;
        }
        let _ = self.save();
    }

    pub fn set_main_crash_state(&mut self, state: &str) {
        if let Some(ref mut s) = self.session
            && let Some(ref mut crashes) = s.crashes
        {
            crashes.main = state.to_string();
        }
    }

    pub fn warn(&mut self, message: impl Into<String>) {
        let msg = message.into();
        let Some(ref mut s) = self.session else {
            return;
        };
        if !s.warnings.iter().any(|w| w == &msg) {
            s.warnings.push(msg);
        }
        if s.warnings.len() > MAX_SESSION_WARNINGS {
            let drain = s.warnings.len() - MAX_SESSION_WARNINGS;
            s.warnings.drain(..drain);
        }
    }

    pub fn record_event(&mut self, module: &str, event: &str, level: &str, details: Value) {
        let Some((state, dir, session_id)) = self
            .session
            .as_ref()
            .map(|s| (s.state, PathBuf::from(&s.directory), s.id.clone()))
        else {
            return;
        };
        if state != DebugSessionState::Active {
            return;
        }
        if self.capacity_reached || self.writer_bytes >= MAX_WRITER_BYTES {
            if let Some(ref mut s) = self.session {
                s.dropped_events = s.dropped_events.saturating_add(1);
            }
            return;
        }
        self.sequence = self.sequence.saturating_add(1);
        let seq = self.sequence;
        let sanitized_details = redact_with_options(details, "", true);
        let line_val = json!({
            "schemaVersion": 1,
            "eventId": format!("{}:{}", self.instance_id, seq),
            "timestamp": now_rfc3339(),
            "sequence": seq,
            "processRole": "main",
            "processId": std::process::id(),
            "processInstanceId": self.instance_id,
            "debugSessionId": session_id,
            "module": module,
            "event": event,
            "level": level,
            "details": sanitized_details,
        });
        let line = line_val.to_string();
        let path = self.active_log_path(&dir);
        if let Some(parent) = path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            self.last_writer_error = Some(e.to_string());
            if let Some(ref mut s) = self.session {
                s.dropped_events = s.dropped_events.saturating_add(1);
            }
            return;
        }
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(mut f) => {
                if let Err(e) = writeln!(f, "{line}") {
                    self.last_writer_error = Some(e.to_string());
                    if let Some(ref mut s) = self.session {
                        s.dropped_events = s.dropped_events.saturating_add(1);
                    }
                } else {
                    self.writer_bytes = self.writer_bytes.saturating_add(line.len() as u64 + 1);
                }
            }
            Err(e) => {
                self.last_writer_error = Some(e.to_string());
                if let Some(ref mut s) = self.session {
                    s.dropped_events = s.dropped_events.saturating_add(1);
                }
            }
        }
    }

    pub fn write_attachment(
        &mut self,
        name: &str,
        value: Value,
        preserve_paths: bool,
    ) -> CoreResult<()> {
        let Some(ref mut s) = self.session else {
            return Ok(());
        };
        if s.state != DebugSessionState::Active || self.capacity_reached {
            return Ok(());
        }
        if !name.ends_with(".json")
            || name.contains("..")
            || name.starts_with('/')
            || name.starts_with('\\')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'))
        {
            return Err(failure("Invalid diagnostic attachment"));
        }
        let safe = redact_with_options(value, "", preserve_paths);
        let body = serde_json::to_vec_pretty(&safe)?;
        if body.len() > MAX_ATTACHMENT_BYTES {
            s.dropped_events = s.dropped_events.saturating_add(1);
            self.warn(format!("{name}: attachment queue capacity reached"));
            return Ok(());
        }
        let target = Path::new(&s.directory).join(name);
        write_atomic_bytes(&target, &body)
    }

    fn read_crash_status(&mut self, files: &[DiagnosticFileEntry]) {
        let Some(ref mut s) = self.session else {
            return;
        };
        let session_dir = PathBuf::from(&s.directory);
        let Some(ref mut crashes) = s.crashes else {
            return;
        };
        let dumps: Vec<&DiagnosticFileEntry> =
            files.iter().filter(|f| f.name.ends_with(".dmp")).collect();
        crashes.dumps = dumps.len();
        crashes.dump_bytes = dumps.iter().map(|f| f.bytes).sum();
        crashes.collectors.clear();
        let mut new_warnings = Vec::new();
        for file in files {
            let is_attach =
                file.name.starts_with("crashes/attach-") && file.name.ends_with(".json");
            let is_crash = (file.name.starts_with("crashes/crash-")
                || file.name.starts_with("crashes/panic-"))
                && file.name.ends_with(".json");
            if !is_attach && !is_crash {
                continue;
            }
            if file.bytes > MAX_ATTACHMENT_BYTES as u64 {
                new_warnings.push(format!("{}: Crash metadata exceeds 16 MiB", file.name));
                continue;
            }
            match fs::read_to_string(session_dir.join(&file.name))
                .ok()
                .and_then(|txt| serde_json::from_str::<Value>(&txt).ok())
            {
                Some(record) => {
                    let pid = record["processId"]
                        .as_u64()
                        .map(|v| v as u32)
                        .or_else(|| {
                            file.name
                                .strip_prefix("crashes/attach-")
                                .and_then(|rest| rest.strip_suffix(".json"))
                                .and_then(|n| n.parse::<u32>().ok())
                        })
                        .unwrap_or(0);
                    let status_str = record["status"].as_str().unwrap_or("");
                    if is_attach {
                        crashes.collectors.push(DebugCollectorStatus {
                            process_id: pid,
                            status: if status_str == "attached" {
                                "attached".into()
                            } else {
                                "failed".into()
                            },
                            architecture: record["architecture"].as_str().map(str::to_owned),
                            stage: record["stage"].as_str().map(str::to_owned),
                            error_code: record["errorCode"].as_i64(),
                        });
                    }
                    if status_str == "failed" || record["dumpStatus"].as_str() == Some("failed") {
                        let stage = record["stage"].as_str().unwrap_or("dump");
                        let code = record["errorCode"]
                            .as_i64()
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "unknown".into());
                        new_warnings.push(match self.locale {
                            crate::i18n::AppLocale::ZhCn => {
                                format!("崩溃采集失败：PID {pid} · {stage} · 系统错误 {code}")
                            }
                            crate::i18n::AppLocale::EnUs => {
                                format!("Crash capture failed: PID {pid} · {stage} · OS error {code}")
                            }
                        });
                    }
                }
                None => {
                    new_warnings.push(format!("{}: invalid crash receipt", file.name));
                }
            }
        }
        crashes.collectors.sort_by_key(|c| c.process_id);
        for w in new_warnings {
            self.warn(w);
        }
    }

    /// Reconciles `.dmp` caps (<= 3 per session), 1 GiB budget, and 7-day ended retention.
    pub fn maintain(&mut self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        struct SessionDiskInfo {
            directory: PathBuf,
            status: DebugSessionStatus,
            bytes: u64,
        }
        let mut sessions = Vec::new();
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            if !is_valid_uuid(&id) {
                continue;
            }
            let status = match self.get(&id) {
                Ok(s) => s,
                Err(e) => {
                    self.warn(format!("Retention: {e}"));
                    continue;
                }
            };
            let dir = PathBuf::from(&status.directory);
            let files = match diagnostic_files(&dir) {
                Ok(f) => f,
                Err(e) => {
                    self.warn(format!("Retention: {e}"));
                    continue;
                }
            };
            let mut dumps: Vec<(DiagnosticFileEntry, std::time::SystemTime)> = files
                .iter()
                .filter(|f| f.name.ends_with(".dmp"))
                .filter_map(|f| {
                    let mtime = fs::metadata(dir.join(&f.name)).ok()?.modified().ok()?;
                    Some((f.clone(), mtime))
                })
                .collect();
            dumps.sort_by_key(|(_, mtime)| *mtime);
            let excess = dumps.len().saturating_sub(MAX_SESSION_DUMPS);
            let mut removed_names = HashSet::new();
            for (old, _) in dumps.into_iter().take(excess) {
                let _ = fs::remove_file(dir.join(&old.name));
                removed_names.insert(old.name);
            }
            let retained: Vec<DiagnosticFileEntry> = files
                .into_iter()
                .filter(|f| !removed_names.contains(&f.name))
                .collect();
            let bytes: u64 = retained.iter().map(|f| f.bytes).sum();
            let is_current = self.session.as_ref().is_some_and(|s| s.id == status.id);
            if is_current {
                if let Some(ref mut s) = self.session {
                    s.bytes = bytes;
                }
                if !removed_names.is_empty() {
                    self.warn(crate::i18n::pick(
                        self.locale,
                        "每个会话最多保留 3 份完成的转储，较早转储已清理",
                        "At most 3 completed dumps are kept per session; older dumps were cleaned up",
                    ));
                }
                self.read_crash_status(&retained);
            }
            sessions.push(SessionDiskInfo {
                directory: dir,
                status,
                bytes,
            });
        }

        let mut total: u64 = sessions.iter().map(|s| s.bytes).sum();
        sessions.sort_by(|a, b| a.status.started_at.cmp(&b.status.started_at));
        let now_ts = Utc::now().timestamp();
        for item in sessions {
            if item.status.state != DebugSessionState::Ended || item.status.pending_export.is_some()
            {
                continue;
            }
            let ended_age = item
                .status
                .ended_at
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| now_ts - dt.timestamp())
                .unwrap_or(0);
            if total <= DEBUG_BUDGET && ended_age <= DEBUG_RETENTION_SECS {
                continue;
            }
            let _ = fs::remove_dir_all(&item.directory);
            if self
                .session
                .as_ref()
                .is_some_and(|s| s.id == item.status.id)
            {
                self.session = None;
                let _ = fs::remove_file(&self.pointer);
            }
            total = total.saturating_sub(item.bytes);
        }

        self.capacity_reached = total >= DEBUG_BUDGET;
        if self.capacity_reached {
            self.warn(crate::i18n::pick(
                self.locale,
                "调试记录达到 1 GiB 上限，新增记录已停止，请结束并导出",
                "Debug recording reached the 1 GiB limit; new entries stopped, please finish and export",
            ));
            if let Some(ref s) = self.session {
                let _ = fs::write(Path::new(&s.directory).join("capacity-reached"), b"");
            }
        }
        if let Some(err) = self.last_writer_error.take() {
            self.warn(err);
        }
        let _ = self.save();
    }

    pub fn attachments_for(
        &self,
        id: &str,
        include_crashes: bool,
    ) -> CoreResult<Vec<(PathBuf, String)>> {
        let session = self.get(id)?;
        let dir = PathBuf::from(&session.directory);
        let files = diagnostic_files(&dir)?;
        Ok(files
            .into_iter()
            .filter(|f| {
                !f.name.starts_with("logs/")
                    && !f.name.ends_with(".tmp")
                    && (include_crashes || !f.name.ends_with(".dmp"))
                    && !f.name.contains("lock")
                    && !f.name.contains("settings.dat")
                    && !f.name.contains("metrics")
            })
            .map(|f| (dir.join(&f.name), format!("debug/{}", f.name)))
            .collect())
    }
}

struct ExportGuard;
impl Drop for ExportGuard {
    fn drop(&mut self) {
        DEBUG_EXPORTING.store(false, Ordering::Release);
    }
}

fn timestamp_iso(value: &Value) -> Option<String> {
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

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Coverage {
    first: Option<String>,
    last: Option<String>,
    events: u64,
    invalid_lines: u64,
    duplicates: u64,
}

#[derive(Clone)]
struct SortLine {
    time: String,
    id: String,
    priority: u8,
    line: String,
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

fn debug_event_line(mut raw: Value, origin: &str, index: u64, fallback_time: &str) -> Option<SortLine> {
    if !raw.is_object() {
        return None;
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
        timestamp_iso(&raw["timestamp"])
    } else {
        timestamp_iso(&raw["details"]["engineTimestamp"])
    };
    let time = native_time
        .clone()
        .or_else(|| timestamp_iso(&raw["timestamp"]))?;
    let id = if let Some((sequence, t)) = native_sequence.filter(|n| *n > 0).zip(native_time) {
        format!("engine:{t}:{sequence}:{event}")
    } else {
        raw["eventId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{origin}:{fallback_time}:{index}"))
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
        line: redact_with_options(raw, "", true).to_string(),
    })
}

fn write_chunk(staging: &Path, chunk: &mut Vec<SortLine>, chunks: &mut Vec<PathBuf>) -> CoreResult<()> {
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

fn report_text(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .unwrap_or_else(|| "unknown".into())
        .replace(['\r', '\n', '`'], " ")
}

async fn capture_snapshot(
    name: &str,
    work: impl std::future::Future<Output = CoreResult<Value>>,
) -> Value {
    let start = Instant::now();
    let mut result = json!({"name": name, "collectedAt": now_rfc3339()});
    match tokio::time::timeout(Duration::from_secs(2), work).await {
        Ok(Ok(value)) => {
            result["status"] = json!("ok");
            result["value"] = redact_with_options(value, "", true);
        }
        Ok(Err(error)) => {
            result["status"] = json!("failed");
            result["error"] = redact_with_options(json!(error.to_string()), "error", true);
        }
        Err(_) => result["status"] = json!("timeout"),
    }
    result["durationMs"] = json!(start.elapsed().as_millis());
    result
}

async fn collect_debug_snapshots(rt: &Arc<TwilightRuntime>) -> Vec<Value> {
    let settings_app = rt.app().clone();
    let core_app = rt.app().clone();
    let audio_app = rt.app().clone();
    let native_app = rt.app().clone();
    let (environment, settings, processes, core, audio, native, services) = tokio::join!(
        capture_snapshot("environment", async {
            Ok(json!({
                "appName": "Twilight Echo GPUI",
                "appVersion": env!("CARGO_PKG_VERSION"),
                "platform": std::env::consts::OS,
                "architecture": std::env::consts::ARCH,
                "cpuCount": std::thread::available_parallelism().ok().map(usize::from),
                "locale": rt.app().resolved_locale().tag(),
                "debugBuild": cfg!(debug_assertions),
            }))
        }),
        capture_snapshot("settings", async move {
            tokio::task::spawn_blocking(move || Ok(serde_json::to_value(settings_app.settings().snapshot())?))
                .await
                .map_err(failure)?
        }),
        capture_snapshot("processes", async {
            Ok(json!({
                "main": { "pid": std::process::id() },
                "pluginWorkers": rt.plugin_manager().worker_diagnostics(None).await,
            }))
        }),
        capture_snapshot("core", async move {
            tokio::task::spawn_blocking(move || {
                let p = core_app.playback().snapshot();
                Ok(json!({
                    "clock": p.clock,
                    "volume": p.volume,
                    "playMode": p.play_mode,
                    "sleepTimer": p.sleep_timer,
                    "scan": core_app.scan_service().snapshot(),
                    "audioRecovery": core_app.playback().audio_recovery_state(),
                }))
            })
            .await
            .map_err(failure)?
        }),
        capture_snapshot("audio", async move {
            tokio::task::spawn_blocking(move || crate::audio_diagnostics::collect(&audio_app))
                .await
                .map_err(failure)?
        }),
        capture_snapshot("native.capabilities", async move {
            tokio::task::spawn_blocking(move || {
                if let Some(n) = native_app.playback().native() {
                    Ok(serde_json::to_value(n.engine.capabilities()?)?)
                } else {
                    Ok(json!({"available": false, "reason": "Native audio engine is not attached"}))
                }
            })
            .await
            .map_err(failure)?
        }),
        capture_snapshot("services", async {
            let plugins: Vec<Value> = rt
                .list_plugins()
                .await
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.manifest.id,
                        "version": p.manifest.version,
                        "enabled": p.enabled,
                        "status": p.status,
                        "error": p.error,
                    })
                })
                .collect();
            let remote = rt.remote_listener_snapshot().await.map(|r| {
                json!({
                    "running": true,
                    "paired": r.paired,
                    "fullControl": r.full_control,
                    "clients": r.clients,
                })
            });
            Ok(json!({
                "plugins": plugins,
                "providers": rt.list_providers().await,
                "remote": remote,
            }))
        }),
    );
    vec![environment, settings, processes, core, audio, native, services]
}

/// Exports a complete debug-session ZIP bundle atomically, preserving local paths while
/// filtering credentials/tokens and honoring `include_crashes` for `.dmp` attachments.
pub async fn export_debug_bundle(
    rt: Arc<TwilightRuntime>,
    session: DebugSessionStatus,
    attachments: Vec<(PathBuf, String)>,
    extra_status: Value,
    destination: PathBuf,
) -> CoreResult<PathBuf> {
    let locale = rt.app().resolved_locale();
    if DEBUG_EXPORTING.swap(true, Ordering::AcqRel) {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "调试包正在导出",
                "Debug bundle is currently exporting",
            )
            .into(),
        ));
    }
    let guard = ExportGuard;
    let snapshots = collect_debug_snapshots(&rt).await;
    let data_dir = rt.app().paths().data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        write_debug_bundle_for(
            &data_dir,
            &session,
            &attachments,
            &extra_status,
            &destination,
            snapshots,
            locale,
        )?;
        Ok(destination)
    })
    .await
    .map_err(failure)?
}

/// Pure filesystem bundle writer exposed for both runtime export and integration tests.
pub fn write_debug_bundle(
    data_dir: &Path,
    session: &DebugSessionStatus,
    attachments: &[(PathBuf, String)],
    extra_status: &Value,
    destination: &Path,
    snapshots: Vec<Value>,
) -> CoreResult<Value> {
    write_debug_bundle_for(
        data_dir,
        session,
        attachments,
        extra_status,
        destination,
        snapshots,
        crate::i18n::AppLocale::ZhCn,
    )
}

/// Locale-aware variant of [`write_debug_bundle`].
pub fn write_debug_bundle_for(
    data_dir: &Path,
    session: &DebugSessionStatus,
    attachments: &[(PathBuf, String)],
    extra_status: &Value,
    destination: &Path,
    snapshots: Vec<Value>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    let snapshots: Vec<Value> = snapshots
        .into_iter()
        .map(|s| redact_with_options(s, "", true))
        .collect();
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".twilight-debug-bundle-")
        .tempdir_in(parent)?;
    let root = staging.path();
    fs::create_dir(root.join("logs"))?;
    let generated = now_rfc3339();
    let mut coverage = Coverage::default();
    let mut missing: Vec<String> = session.warnings.clone();
    let mut files: Vec<String> = Vec::new();
    let mut crash_summaries: Vec<String> = Vec::new();
    let mut process_summaries: Vec<String> = Vec::new();

    // 1. Copy & sanitize debug session logs (+ problem markers if present)
    let mut log_sources: Vec<PathBuf> = Vec::new();
    let session_logs_dir = Path::new(&session.directory).join("logs");
    for entry in walkdir::WalkDir::new(&session_logs_dir)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file() {
            let n = entry.file_name().to_string_lossy();
            if n.ends_with(".jsonl") || n.ends_with(".log") {
                log_sources.push(entry.path().to_path_buf());
            }
        }
    }
    let marker_log = data_dir.join("logs").join("problem-markers.log");
    if marker_log.is_file() {
        log_sources.push(marker_log);
    }

    let mut chunk = Vec::new();
    let mut chunks = Vec::new();
    let mut chunk_bytes = 0usize;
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

    for (index, source) in log_sources.into_iter().enumerate() {
        let name = format!("logs/debug-{index:04}.jsonl");
        let input = match File::open(&source) {
            Ok(f) => f,
            Err(e) => {
                missing.push(format!("{name}: {e}"));
                continue;
            }
        };
        let mut reader = BoundedLines {
            read: BufReader::new(input.take(MAX_WRITER_BYTES)),
            invalid: 0,
        };
        let mut writer = BufWriter::new(File::create(root.join(&name))?);
        let mut ordinal = 0u64;
        while let Some(line) = reader.next()? {
            ordinal += 1;
            let Ok(raw) = serde_json::from_str::<Value>(&line) else {
                coverage.invalid_lines += 1;
                continue;
            };
            if let Some(entry) = debug_event_line(raw, &format!("debug-{index:04}"), ordinal, &generated) {
                push(entry, &mut writer)?;
            } else {
                coverage.invalid_lines += 1;
            }
        }
        coverage.invalid_lines += reader.invalid;
        writer.flush()?;
        files.push(name);
    }
    drop(push);
    write_chunk(root, &mut chunk, &mut chunks)?;

    // Merge sorted chunks into timeline.jsonl & markers.json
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
            if order.len() > 10_000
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

    let mut markers_file = BufWriter::new(File::create(root.join("markers.json"))?);
    serde_json::to_writer_pretty(&mut markers_file, &markers)?;
    writeln!(markers_file)?;
    markers_file.flush()?;
    files.push("markers.json".into());

    let mut snapshots_file = BufWriter::new(File::create(root.join("snapshots.json"))?);
    serde_json::to_writer_pretty(&mut snapshots_file, &snapshots)?;
    writeln!(snapshots_file)?;
    snapshots_file.flush()?;
    files.push("snapshots.json".into());

    // 2. Copy & sanitize debug/* attachments
    let mut attachment_bytes = 0u64;
    for (source, name) in attachments {
        if !name.starts_with("debug/") || name.contains("..") {
            return Err(failure("Invalid attachment name"));
        }
        let Ok(meta) = fs::metadata(source) else {
            missing.push(format!("{name}: missing"));
            continue;
        };
        let size = meta.len();
        if attachment_bytes.saturating_add(size) > DEBUG_BUDGET {
            missing.push(format!("{name}: capacity exceeded"));
            continue;
        }
        let target = root.join(name);
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        if name.ends_with(".json") {
            if size > MAX_ATTACHMENT_BYTES as u64 {
                missing.push(format!("{name}: JSON exceeds 16 MiB"));
                continue;
            }
            match fs::read_to_string(source)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            {
                Some(raw) => {
                    let value = redact_with_options(raw, "", true);
                    if name.starts_with("debug/processes/") {
                        let cached_fallback = json!(crate::i18n::pick(
                            locale,
                            "见缓存快照",
                            "See cached snapshot"
                        ));
                        process_summaries.push(match locale {
                            crate::i18n::AppLocale::ZhCn => format!(
                                "- {} · PID {} · {} · 最后采集 {} · {}",
                                report_text(&value["role"]),
                                report_text(&value["processId"]),
                                if value["alive"] == true { "采集时存活" } else { "已退出" },
                                report_text(&value["snapshot"]["collectedAt"]),
                                report_text(
                                    value
                                        .get("error")
                                        .or_else(|| value.get("captureState"))
                                        .unwrap_or(&cached_fallback),
                                ),
                            ),
                            crate::i18n::AppLocale::EnUs => format!(
                                "- {} · PID {} · {} · Last captured {} · {}",
                                report_text(&value["role"]),
                                report_text(&value["processId"]),
                                if value["alive"] == true {
                                    "Alive when captured"
                                } else {
                                    "Exited"
                                },
                                report_text(&value["snapshot"]["collectedAt"]),
                                report_text(
                                    value
                                        .get("error")
                                        .or_else(|| value.get("captureState"))
                                        .unwrap_or(&cached_fallback),
                                ),
                            ),
                        });
                    }
                    if name.starts_with("debug/crashes/") && !value["exceptionCode"].is_null() {
                        crash_summaries.push(match locale {
                            crate::i18n::AppLocale::ZhCn => format!(
                                "- PID {} · 异常 {} · 地址 {} · 转储 {}",
                                report_text(&value["processId"]),
                                report_text(&value["exceptionCode"]),
                                report_text(&value["exceptionAddress"]),
                                report_text(&value["dumpStatus"]),
                            ),
                            crate::i18n::AppLocale::EnUs => format!(
                                "- PID {} · Exception {} · Address {} · Dump {}",
                                report_text(&value["processId"]),
                                report_text(&value["exceptionCode"]),
                                report_text(&value["exceptionAddress"]),
                                report_text(&value["dumpStatus"]),
                            ),
                        });
                    }
                    if name == "debug/windows/application-errors.json"
                        && let Some(events) = value["events"].as_array()
                    {
                        for ev in events.iter().rev().take(20).rev() {
                            crash_summaries.push(match locale {
                                crate::i18n::AppLocale::ZhCn => format!(
                                    "- {} · PID {} · 异常 {} · {} + {}",
                                    report_text(&ev["timestamp"]),
                                    report_text(&ev["processId"]),
                                    report_text(&ev["exceptionCode"]),
                                    report_text(&ev["module"]),
                                    report_text(&ev["faultingOffset"]),
                                ),
                                crate::i18n::AppLocale::EnUs => format!(
                                    "- {} · PID {} · Exception {} · {} + {}",
                                    report_text(&ev["timestamp"]),
                                    report_text(&ev["processId"]),
                                    report_text(&ev["exceptionCode"]),
                                    report_text(&ev["module"]),
                                    report_text(&ev["faultingOffset"]),
                                ),
                            });
                        }
                    }
                    let mut out = BufWriter::new(File::create(&target)?);
                    serde_json::to_writer_pretty(&mut out, &value)?;
                    out.flush()?;
                }
                None => {
                    missing.push(format!("{name}: invalid JSON"));
                    continue;
                }
            }
        } else if name.ends_with(".jsonl") {
            let Ok(in_file) = File::open(source) else {
                missing.push(format!("{name}: unreadable"));
                continue;
            };
            let mut reader = BoundedLines {
                read: BufReader::new(in_file.take(MAX_WRITER_BYTES)),
                invalid: 0,
            };
            let mut out = BufWriter::new(File::create(&target)?);
            while let Some(line) = reader.next()? {
                if let Ok(parsed) = serde_json::from_str::<Value>(&line) {
                    writeln!(out, "{}", redact_with_options(parsed, "", true))?;
                }
            }
            out.flush()?;
        } else if name.ends_with(".dmp") {
            fs::copy(source, &target)?;
        } else {
            continue;
        }
        files.push(name.clone());
        attachment_bytes = attachment_bytes.saturating_add(size);
    }

    let has_dmp = files.iter().any(|n| n.ends_with(".dmp"));
    let snapshot_failures: Vec<String> = snapshots
        .iter()
        .filter(|s| s["status"] != "ok")
        .filter_map(|s| s["name"].as_str().map(str::to_owned))
        .collect();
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

    let marker_lines = markers
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(|entry| {
            format!(
                "- {} · {} · operationId={} · requestId={}",
                report_text(&entry["timestamp"]),
                report_text(
                    entry["details"]
                        .get("note")
                        .filter(|v| !v.as_str().unwrap_or("").is_empty())
                        .unwrap_or(&entry["event"]),
                ),
                report_text(&entry["operationId"]),
                report_text(&entry["requestId"]),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let none_label = crate::i18n::pick(locale, "无", "None");
    let readme = match locale {
        crate::i18n::AppLocale::ZhCn => format!(
            "# Twilight Echo 诊断包\n\n生成时间：{generated}\n\n日志覆盖：{} → {}\n\n记录 {} 条事件；去重 {} 条；无效或截断记录 {} 条。\n\n## 调试会话\n\n{} · {}\n\n完整本地路径已保留。认证字段已过滤。{}\n\n问题标记见 markers.json；进程最后状态见 debug/processes/；系统异常和模块清单见 debug/windows/ 与 debug/crashes/。\n\n## 问题标记与相关操作\n\n{}\n\n## 故障进程与异常\n\n{}\n\n## 进程最后状态\n\n{}\n\n## 采集状态\n\n{}\n\n缺失文件：{}\n\n## 最近的重要事件\n\n{}\n\n文本日志过滤认证信息并保留完整本地路径。文件只在本机保存。\n",
            coverage.first.as_deref().unwrap_or(none_label),
            coverage.last.as_deref().unwrap_or(none_label),
            coverage.events,
            coverage.duplicates,
            coverage.invalid_lines,
            session.id,
            session.started_at,
            if has_dmp {
                "包含崩溃转储；转储可能含敏感内存片段，未经过文本脱敏。"
            } else {
                "未包含崩溃转储。"
            },
            if marker_lines.is_empty() {
                "本次会话没有人工标记。".into()
            } else {
                marker_lines
            },
            if crash_summaries.is_empty() {
                "没有采集到系统异常记录；转储文件和采集失败原因见 debug/crashes/ 与会话状态。".into()
            } else {
                crash_summaries
                    .iter()
                    .rev()
                    .take(20)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            },
            if process_summaries.is_empty() {
                "未取得进程缓存。".into()
            } else {
                process_summaries
                    .iter()
                    .rev()
                    .take(32)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            },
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
            },
        ),
        crate::i18n::AppLocale::EnUs => format!(
            "# Twilight Echo Diagnostics Bundle\n\nGenerated at: {generated}\n\nLog coverage: {} -> {}\n\nRecorded {} events; deduplicated {}; invalid or truncated lines: {}.\n\n## Debug Session\n\n{} · {}\n\nFull local paths are preserved. Credentials are redacted. {}\n\nSee markers.json for problem markers; debug/processes/ for last process state; debug/windows/ and debug/crashes/ for system exceptions and module lists.\n\n## Problem Markers & Related Operations\n\n{}\n\n## Faulting Processes & Exceptions\n\n{}\n\n## Last Process States\n\n{}\n\n## Collection Status\n\n{}\n\nMissing files: {}\n\n## Recent Notable Events\n\n{}\n\nText logs redact credentials while preserving full local paths. Files stay stored locally only.\n",
            coverage.first.as_deref().unwrap_or(none_label),
            coverage.last.as_deref().unwrap_or(none_label),
            coverage.events,
            coverage.duplicates,
            coverage.invalid_lines,
            session.id,
            session.started_at,
            if has_dmp {
                "Includes crash dumps; dumps may contain sensitive memory fragments and are not text-redacted."
            } else {
                "Does not include crash dumps."
            },
            if marker_lines.is_empty() {
                "No manual markers were recorded in this session.".into()
            } else {
                marker_lines
            },
            if crash_summaries.is_empty() {
                "No system exception records were collected; see debug/crashes/ and session status for dump files and failure details.".into()
            } else {
                crash_summaries
                    .iter()
                    .rev()
                    .take(20)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            },
            if process_summaries.is_empty() {
                "No cached process state was obtained.".into()
            } else {
                process_summaries
                    .iter()
                    .rev()
                    .take(32)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            },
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
            },
        ),
    };
    fs::write(root.join("README.md"), readme)?;
    files.push("README.md".into());

    let mut hashes = Vec::new();
    for name in &files {
        let mut file = File::open(root.join(name))?;
        let mut digest = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut bytes = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
            bytes += n as u64;
        }
        hashes.push(json!({
            "name": name,
            "bytes": bytes,
            "sha256": format!("{:x}", digest.finalize()),
        }));
    }

    let manifest = json!({
        "schemaVersion": 1,
        "generatedAt": generated,
        "coverage": coverage,
        "status": redact_with_options(extra_status.clone(), "", true),
        "missing": missing,
        "snapshotFailures": snapshot_failures,
        "files": hashes,
        "privacy": {
            "localOnly": true,
            "audioPayloadCaptured": false,
            "credentialsCaptured": if has_dmp { Value::String("possible-in-crash-dumps".into()) } else { Value::Bool(false) },
            "fullPathsCaptured": true,
            "crashDumpsIncluded": has_dmp,
        }
    });
    let mut mf = BufWriter::new(File::create(root.join("manifest.json"))?);
    serde_json::to_writer_pretty(&mut mf, &manifest)?;
    writeln!(mf)?;
    mf.flush()?;
    files.push("manifest.json".into());

    let mut partial = tempfile::Builder::new()
        .prefix(".TwilightEcho-debug-")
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

    #[test]
    fn lifecycle_transitions_and_boot_recovery() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("debug-sessions");

        // Normal session without crash capture starts immediately as Active and ends cleanly.
        let mut ctrl = DebugSessionController::new(&root);
        assert!(ctrl.current().is_none());
        let s1 = ctrl.start(false).expect("start normal");
        assert_eq!(s1.state, DebugSessionState::Active);
        assert!(!s1.capture_crashes);
        assert!(ctrl.start(false).is_err(), "cannot start concurrent session");
        let stopped = ctrl.stop().expect("stop normal");
        assert_eq!(stopped.state, DebugSessionState::Ended);

        // Crash capture session starts in RestartRequired -> Boot transitions to Active -> Stop -> Stopping -> Boot transitions to Ended.
        let s2 = ctrl.start(true).expect("start crash capture");
        assert_eq!(s2.state, DebugSessionState::RestartRequired);
        assert_eq!(s2.crashes.as_ref().unwrap().main, "pending");

        let mut reboot1 = DebugSessionController::new(&root);
        let active = reboot1.boot().expect("boot 1");
        assert_eq!(active.id, s2.id);
        assert_eq!(active.state, DebugSessionState::Active);

        let stopping = reboot1.stop().expect("stop crash capture");
        assert_eq!(stopping.state, DebugSessionState::Stopping);
        reboot1
            .queue_export(Path::new("C:\\Exports\\debug.zip"), true)
            .expect("queue export");

        let mut reboot2 = DebugSessionController::new(&root);
        let ended = reboot2.boot().expect("boot 2");
        assert_eq!(ended.state, DebugSessionState::Ended);
        assert_eq!(ended.crashes.as_ref().unwrap().main, "stopped");
        assert_eq!(
            ended.pending_export.as_ref().unwrap().destination,
            "C:\\Exports\\debug.zip"
        );
        reboot2.export_result(None);
        assert!(reboot2.current().unwrap().pending_export.is_none());
    }

    #[test]
    fn maintain_prunes_dumps_to_three_and_writes_debug_bundle_preserving_local_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("debug-sessions");
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ctrl = DebugSessionController::new(&root);
        let sess = ctrl.start(false).expect("start");
        ctrl.record_event(
            "audio",
            "problem.marked",
            "warn",
            json!({
                "note": "crackling on C:\\Music\\Track.flac",
                "token": "secret-token-should-redact",
                "markerId": "m-1",
            }),
        );
        ctrl.write_attachment(
            "directories.json",
            json!({ "logs": data.join("logs").to_string_lossy(), "password": "pw" }),
            true,
        )
        .expect("write attachment");
        ctrl.write_attachment(
            "windows/application-errors.json",
            json!({ "status": "ok", "events": [{ "timestamp": "2026-11-27T01:00:00Z", "processId": 42, "exceptionCode": "0xc0000005", "module": "foo.dll", "faultingOffset": "0x10" }] }),
            true,
        )
        .expect("write win errors");

        // Write 5 dummy dumps with staggered timestamps; maintain() should retain only newest 3.
        let crashes = Path::new(&sess.directory).join("crashes");
        fs::create_dir_all(&crashes).unwrap();
        for i in 1..=5 {
            fs::write(crashes.join(format!("crash-{i}.dmp")), vec![i as u8; 32]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        ctrl.maintain();
        let remaining_dmps: Vec<_> = fs::read_dir(&crashes)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".dmp"))
            .collect();
        assert_eq!(remaining_dmps.len(), 3);
        let cur = ctrl.current().unwrap();
        assert_eq!(cur.crashes.as_ref().unwrap().dumps, 3);
        assert!(cur.warnings.iter().any(|w| w.contains("最多保留 3 份")));

        // Attachments with include_crashes=false exclude .dmp; true includes .dmp.
        let att_no_dmp = ctrl.attachments_for(&sess.id, false).unwrap();
        assert!(!att_no_dmp.iter().any(|(_, n)| n.ends_with(".dmp")));
        let att_with_dmp = ctrl.attachments_for(&sess.id, true).unwrap();
        assert_eq!(
            att_with_dmp
                .iter()
                .filter(|(_, n)| n.ends_with(".dmp"))
                .count(),
            3
        );

        // Write ZIP bundle and verify manifest, local path preservation, and secret redaction.
        let dest = dir.path().join("bundle.zip");
        let manifest = write_debug_bundle(
            &data,
            &cur,
            &att_with_dmp,
            &json!({ "ok": true }),
            &dest,
            vec![json!({"name":"env","status":"ok","durationMs":1,"value":{"os":"windows"}})],
        )
        .expect("write bundle");
        assert_eq!(manifest["privacy"]["fullPathsCaptured"], true);
        assert_eq!(manifest["privacy"]["crashDumpsIncluded"], true);
        assert_eq!(
            manifest["privacy"]["credentialsCaptured"],
            "possible-in-crash-dumps"
        );

        let mut zip = zip::ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut timeline = String::new();
        zip.by_name("timeline.jsonl")
            .unwrap()
            .read_to_string(&mut timeline)
            .unwrap();
        assert!(timeline.contains("Track.flac"));
        assert!(!timeline.contains("secret-token-should-redact"));

        let mut readme = String::new();
        zip.by_name("README.md")
            .unwrap()
            .read_to_string(&mut readme)
            .unwrap();
        assert!(readme.contains("## 调试会话"));
        assert!(readme.contains("## 问题标记与相关操作"));
        assert!(readme.contains("## 故障进程与异常"));
        assert!(readme.contains("foo.dll"));
    }
}
