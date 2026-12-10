//! Desktop debug session coordinator (`desktopDebug.ts` + `DebugSessionNotice.vue` parity).
//!
//! Lives inside [`crate::desktop_session::SessionContext`] so timed debug sessions and the
//! floating `DebugSessionNotice` banner survive route changes and Afterglow window unloads.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::DateTime;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, BoxShadow, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, px, rgb,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use twilight_core::TwilightRuntime;
use twilight_core::debug_session::{
    DebugSessionController, DebugSessionState, DebugSessionStatus,
};
use twilight_theme::ThemeMode;
use twilight_ui::ActiveThemeState;
use twilight_win32::crash_capture::{
    clear_in_process_capture, collect_windows_crash_evidence, collect_windows_modules,
    configure_debug_env, install_in_process_capture,
};

use crate::app_controller::{AppEvent, SharedEventQueue, push_event, settings_controller};

#[derive(Default)]
struct DebugUiPrefs {
    telemetry_enabled: bool,
    capture_crashes: bool,
    include_crashes: bool,
    debug_busy: bool,
    debug_busy_action: String,
    notice_error: String,
    last_audio_crash_count: u64,
    last_module_snapshot: String,
    last_ui_json: String,
}

/// Snapshot projected to `DebugSessionNotice` overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugNoticeSnapshot {
    pub id: String,
    pub state: DebugSessionState,
    pub started_at_ms: i64,
    pub bytes: u64,
    pub capture_crashes: bool,
    pub warnings: Vec<String>,
    pub busy: bool,
    pub error: String,
}

/// Process-lifetime owner of timed debug sessions, Windows crash capture hooks, and `ui-status.json`.
pub struct DebugSessionHost {
    data_dir: PathBuf,
    sessions_root: PathBuf,
    controller: Mutex<DebugSessionController>,
    prefs: Mutex<DebugUiPrefs>,
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn parse_rfc3339_ms(raw: &str) -> i64 {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|_| now_epoch_ms())
}

fn write_json_atomic(path: &Path, body: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_data()?;
    }
    fs::rename(&tmp, path)
}

impl DebugSessionHost {
    /// Initializes `DebugSessionController`, runs `boot()` before child processes spawn,
    /// configures `TWILIGHT_DEBUG_*` env vars, and installs in-process crash capture if active.
    pub fn boot(data_dir: &Path) -> Self {
        let sessions_root = data_dir.join("logs").join("debug-sessions");
        let mut ctrl = DebugSessionController::new(&sessions_root);
        let booted = ctrl.boot();

        let mut prefs = DebugUiPrefs {
            telemetry_enabled: true,
            ..Default::default()
        };

        if let Some(ref session) = booted {
            prefs.capture_crashes = session.capture_crashes;
            prefs.include_crashes = session.capture_crashes;

            if session.state == DebugSessionState::Active {
                let session_dir = Path::new(&session.directory);
                configure_debug_env(Some(&session.id), Some(session_dir), session.capture_crashes);
                if session.capture_crashes {
                    let install = install_in_process_capture(&session.id, session_dir);
                    ctrl.set_main_crash_state(&install.main_state);
                    if !install.helper_available {
                        ctrl.warn(
                            "原生崩溃 helper 缺失，独立 VST3/ASIO 进程无法采集转储",
                        );
                    }
                    if let Some(err) = install.error {
                        ctrl.warn(format!("主进程崩溃采集启用失败：{err}"));
                    }
                }
                let _ = ctrl.write_attachment(
                    "directories.json",
                    Self::directories_payload(data_dir),
                    true,
                );
            } else {
                configure_debug_env(None, None, false);
                clear_in_process_capture();
            }
        } else {
            configure_debug_env(None, None, false);
            clear_in_process_capture();
        }
        ctrl.maintain();

        let host = Self {
            data_dir: data_dir.to_path_buf(),
            sessions_root,
            controller: Mutex::new(ctrl),
            prefs: Mutex::new(prefs),
        };
        host.sync_ui_status();
        host
    }

    /// Lightweight non-booting instance for isolated visual probes and smoke harnesses.
    pub fn disabled(data_dir: &Path) -> Self {
        let sessions_root = data_dir.join("logs").join("debug-sessions");
        Self {
            data_dir: data_dir.to_path_buf(),
            sessions_root: sessions_root.clone(),
            controller: Mutex::new(DebugSessionController::new(&sessions_root)),
            prefs: Mutex::new(DebugUiPrefs::default()),
        }
    }

    fn directories_payload(data_dir: &Path) -> Value {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        json!({
            "executable": exe,
            "dataDir": data_dir.to_string_lossy(),
            "logs": data_dir.join("logs").to_string_lossy(),
            "workingDirectory": cwd,
            "temporaryDirectory": std::env::temp_dir().to_string_lossy(),
        })
    }

    /// Attaches live `TwilightRuntime` settings & native audio engine debug capture.
    pub fn attach_runtime(&self, rt: &Arc<TwilightRuntime>) {
        let telemetry_enabled = rt.app().settings().snapshot().telemetry_enabled;
        self.prefs.lock().telemetry_enabled = telemetry_enabled;

        let active = {
            let ctrl = self.controller.lock();
            ctrl.current()
                .filter(|s| s.state == DebugSessionState::Active)
        };
        if let Some(session) = active {
            let _ = twilight_core::tae::ffi::Engine::set_debug_capture(
                &session.id,
                &session.directory,
            );
            if let Some(native) = rt.app().playback().native() {
                self.prefs.lock().last_audio_crash_count = native.engine.unplanned_crash_count();
            }
        }
        self.sync_ui_status();
    }

    pub fn current(&self) -> Option<DebugSessionStatus> {
        self.controller.lock().current()
    }

    pub fn get(&self, id: &str) -> Result<DebugSessionStatus, String> {
        self.controller.lock().get(id).map_err(|e| e.to_string())
    }

    pub fn is_active(&self) -> bool {
        self.controller
            .lock()
            .current()
            .is_some_and(|s| s.state == DebugSessionState::Active)
    }

    pub fn capture_crashes_pref(&self) -> bool {
        self.prefs.lock().capture_crashes
    }

    pub fn include_crashes_pref(&self) -> bool {
        self.prefs.lock().include_crashes
    }

    pub fn set_telemetry_enabled(&self, enabled: bool) {
        self.prefs.lock().telemetry_enabled = enabled;
        self.sync_ui_status();
    }

    pub fn set_capture_crashes(&self, enabled: bool) {
        self.prefs.lock().capture_crashes = enabled;
        self.sync_ui_status();
    }

    pub fn set_include_crashes(&self, enabled: bool) {
        self.prefs.lock().include_crashes = enabled;
        self.sync_ui_status();
    }

    pub fn set_busy(&self, busy: bool, action: &str) {
        {
            let mut prefs = self.prefs.lock();
            prefs.debug_busy = busy;
            prefs.debug_busy_action = if busy {
                action.to_string()
            } else {
                String::new()
            };
            if busy {
                prefs.notice_error.clear();
            }
        }
        self.sync_ui_status();
    }

    pub fn set_notice_error(&self, error: String) {
        self.prefs.lock().notice_error = error;
        self.sync_ui_status();
    }

    pub fn start_session(
        &self,
        capture_crashes: bool,
        rt: Option<&Arc<TwilightRuntime>>,
    ) -> Result<DebugSessionStatus, String> {
        let session = {
            let mut ctrl = self.controller.lock();
            let s = ctrl.start(capture_crashes).map_err(|e| e.to_string())?;
            ctrl.record_event(
                "diagnostics",
                "debug.started",
                "info",
                json!({ "id": s.id, "captureCrashes": capture_crashes }),
            );
            if !capture_crashes {
                configure_debug_env(Some(&s.id), Some(Path::new(&s.directory)), false);
                let _ = ctrl.write_attachment(
                    "directories.json",
                    Self::directories_payload(&self.data_dir),
                    true,
                );
            }
            s
        };
        {
            let mut prefs = self.prefs.lock();
            prefs.capture_crashes = capture_crashes;
            prefs.include_crashes = capture_crashes;
            prefs.notice_error.clear();
            prefs.last_module_snapshot.clear();
            if let Some(rt) = rt
                && let Some(native) = rt.app().playback().native()
            {
                prefs.last_audio_crash_count = native.engine.unplanned_crash_count();
            }
        }
        if !capture_crashes {
            let _ = twilight_core::tae::ffi::Engine::set_debug_capture(
                &session.id,
                &session.directory,
            );
        }
        self.sync_ui_status();
        Ok(session)
    }

    pub fn queue_export(&self, destination: &Path, include_crashes: bool) -> Result<(), String> {
        let res = self
            .controller
            .lock()
            .queue_export(destination, include_crashes)
            .map_err(|e| e.to_string());
        self.sync_ui_status();
        res
    }

    pub fn export_result(&self, error: Option<String>) {
        self.controller.lock().export_result(error);
        self.sync_ui_status();
    }

    pub fn stop_session(&self) -> Option<DebugSessionStatus> {
        let stopped = {
            let mut ctrl = self.controller.lock();
            ctrl.record_event("diagnostics", "debug.stopped", "info", json!({}));
            ctrl.stop()
        };
        configure_debug_env(None, None, false);
        clear_in_process_capture();
        let _ = twilight_core::tae::ffi::Engine::set_debug_capture("", "");
        self.sync_ui_status();
        stopped
    }

    pub fn attachments_for(
        &self,
        id: &str,
        include_crashes: bool,
    ) -> Result<Vec<(PathBuf, String)>, String> {
        self.controller
            .lock()
            .attachments_for(id, include_crashes)
            .map_err(|e| e.to_string())
    }

    pub fn mark_problem(&self, note: &str) {
        let mut ctrl = self.controller.lock();
        ctrl.record_event(
            "diagnostics",
            "problem.marked",
            "warn",
            json!({ "note": note }),
        );
    }

    /// Periodic 15s evidence collection (`collectDesktopDebugEvidence` parity).
    pub fn collect_evidence(&self, rt: Option<&Arc<TwilightRuntime>>) {
        let (session_opt, audio_host_pid, crash_count, audio_alive) = {
            let mut ctrl = self.controller.lock();
            ctrl.maintain();
            let s = ctrl.current();
            let (pid, count, alive) = rt
                .and_then(|r| r.app().playback().native())
                .map(|n| (n.engine.host_pid(), n.engine.unplanned_crash_count(), n.engine.is_alive()))
                .unwrap_or((None, 0, false));
            (s, pid, count, alive)
        };

        let Some(session) = session_opt else {
            self.sync_ui_status();
            return;
        };
        if session.state != DebugSessionState::Active {
            self.sync_ui_status();
            return;
        }

        let mut pids = vec![std::process::id()];
        if let Some(pid) = audio_host_pid {
            pids.push(pid);
        }

        // 1. Track unexpected audio-host exits via `tae` supervisor counter.
        let prev_crashes = {
            let mut prefs = self.prefs.lock();
            let prev = prefs.last_audio_crash_count;
            prefs.last_audio_crash_count = crash_count;
            prev
        };
        {
            let mut ctrl = self.controller.lock();
            let _ = ctrl.write_attachment(
                "processes/audio-host.json",
                json!({
                    "role": "twilight-audio-host",
                    "processId": audio_host_pid,
                    "alive": audio_alive,
                    "debugSessionId": session.id,
                    "captureState": if audio_alive { "active" } else { "exited" },
                    "unplannedCrashCount": crash_count,
                    "snapshot": { "collectedAt": chrono::Utc::now().to_rfc3339() },
                }),
                true,
            );
            if crash_count > prev_crashes {
                ctrl.warn("音频服务进程发生非预期退出，已记录诊断信息");
                ctrl.record_event(
                    "audio",
                    "host.crashed",
                    "error",
                    json!({ "unplannedCrashCount": crash_count }),
                );
            }
        }

        // 2. Windows module inventory (only emit attachment when changed)
        let modules = collect_windows_modules(&pids);
        let modules_text = serde_json::to_string(&modules).unwrap_or_default();
        let modules_changed = {
            let mut prefs = self.prefs.lock();
            if prefs.last_module_snapshot != modules_text {
                prefs.last_module_snapshot = modules_text;
                true
            } else {
                false
            }
        };
        if modules_changed {
            let mut ctrl = self.controller.lock();
            let _ = ctrl.write_attachment(
                &format!("windows/modules-{}.json", now_epoch_ms()),
                json!({
                    "collectedAt": chrono::Utc::now().to_rfc3339(),
                    "processes": modules,
                }),
                true,
            );
            for rec in &modules {
                if rec["status"] == "failed" {
                    ctrl.warn(format!(
                        "模块清单采集失败：PID {} · {}",
                        rec["processId"],
                        rec["error"].as_str().unwrap_or("unknown")
                    ));
                }
            }
        }

        // 3. Windows Application Error Event ID 1000 + OS build info
        let errors = collect_windows_crash_evidence(&session.started_at, &pids);
        {
            let mut ctrl = self.controller.lock();
            let _ = ctrl.write_attachment("windows/application-errors.json", errors.clone(), true);
            if errors["status"] == "failed" {
                ctrl.warn(format!(
                    "系统崩溃事件采集失败：{}",
                    errors["error"].as_str().unwrap_or("unknown")
                ));
            }
            ctrl.maintain();
        }
        self.sync_ui_status();
    }

    pub fn flush_on_shutdown(&self) {
        let mut ctrl = self.controller.lock();
        ctrl.maintain();
        drop(ctrl);
        self.sync_ui_status();
    }

    pub fn notice_snapshot(&self) -> Option<DebugNoticeSnapshot> {
        let ctrl = self.controller.lock();
        let session = ctrl.current()?;
        if session.state == DebugSessionState::Ended {
            return None;
        }
        let prefs = self.prefs.lock();
        Some(DebugNoticeSnapshot {
            id: session.id,
            state: session.state,
            started_at_ms: parse_rfc3339_ms(&session.started_at),
            bytes: session.bytes,
            capture_crashes: session.capture_crashes,
            warnings: session.warnings,
            busy: prefs.debug_busy,
            error: prefs.notice_error.clone(),
        })
    }

    pub fn status_value(&self) -> Value {
        let resident = twilight_core::diagnostics_bundle::status(&self.data_dir);
        let debug = self.controller.lock().current();
        json!({
            "resident": resident,
            "debug": debug,
        })
    }

    /// Writes compact `<data_dir>/logs/debug-sessions/ui-status.json` for `system.rs` Option B polling.
    pub fn sync_ui_status(&self) {
        let resident = twilight_core::diagnostics_bundle::status(&self.data_dir);
        let session = self.controller.lock().current();
        let debug_json = session.map(|s| {
            let started_at_ms = parse_rfc3339_ms(&s.started_at);
            json!({
                "id": s.id,
                "startedAtMs": started_at_ms,
                "state": s.state,
                "captureCrashes": s.capture_crashes,
                "bytes": s.bytes,
                "droppedEvents": s.dropped_events,
                "warnings": s.warnings,
                "crashes": s.crashes,
                "pendingExport": s.pending_export,
                "processes": s.processes.unwrap_or_default(),
            })
        });
        let resident_err = match &resident["error"] {
            Value::Null => String::new(),
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join("；"),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let payload = {
            let prefs = self.prefs.lock();
            json!({
                "telemetryEnabled": prefs.telemetry_enabled,
                "captureCrashes": prefs.capture_crashes,
                "includeCrashes": prefs.include_crashes,
                "debugBusy": prefs.debug_busy,
                "debugBusyAction": prefs.debug_busy_action,
                "residentBytes": resident["bytes"].as_u64(),
                "residentError": resident_err,
                "residentWarnings": [],
                "residentDroppedEvents": resident["droppedEvents"].as_u64().unwrap_or(0),
                "debug": debug_json,
            })
        };
        let text = payload.to_string();
        let changed = {
            let mut prefs = self.prefs.lock();
            if prefs.last_ui_json != text {
                prefs.last_ui_json = text.clone();
                true
            } else {
                false
            }
        };
        if changed {
            let _ = write_json_atomic(&self.sessions_root.join("ui-status.json"), &text);
        }
    }
}

/// Builds the floating `DebugSessionNotice` GPUI element mounted via
/// [`twilight_shell::AppShellView::set_debug_session_notice_builder`].
pub fn build_debug_session_notice_element(
    host: &Arc<DebugSessionHost>,
    eq: &SharedEventQueue,
    _show_player_bar: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let snap = host.notice_snapshot()?;
    let theme = ActiveThemeState::for_window(window, cx);
    let dark = theme.is_none_or(|t| {
        matches!(
            t.mode,
            ThemeMode::Dark
        ) || t.palette.app_bg.l < 0.5
    });
    let focus_border = theme
        .and_then(|t| t.tokens.color_opt("--te-control-focus-color"))
        .or_else(|| theme.map(|t| t.palette.primary))
        .unwrap_or_else(|| rgb(0x3b82f6).into());
    let bg = theme
        .and_then(|t| t.tokens.color_opt("--te-settings-control-bg"))
        .unwrap_or_else(|| if dark { rgb(0x181818) } else { rgb(0xffffff) }.into());
    let text_color = theme
        .and_then(|t| t.tokens.color_opt("--te-settings-text"))
        .unwrap_or_else(|| if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) }.into());
    let shadow = vec![BoxShadow {
        color: gpui::Hsla::from(rgb(0)).opacity(if dark { 0.36 } else { 0.14 }),
        offset: gpui::point(px(0.), px(10.)),
        blur_radius: px(28.),
        spread_radius: px(0.),
        inset: false,
    }];

    let minutes = ((now_epoch_ms() - snap.started_at_ms).max(0)) / 60_000;
    let mib = snap.bytes as f64 / 1_048_576.0;
    let state_label = if snap.state == DebugSessionState::Active {
        "调试记录中"
    } else {
        "等待重启"
    };
    let status_line = format!("● {state_label} · {minutes} 分钟 · {mib:.1} MiB");
    let detail_line = if !snap.error.is_empty() {
        Some(snap.error)
    } else {
        snap.warnings.last().cloned()
    };

    let eq_finish = eq.clone();
    let busy = snap.busy;

    let mut card = div()
        .id("debug-session-notice")
        .max_w(px(440.0))
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(focus_border)
        .bg(bg)
        .shadow(shadow)
        .text_color(text_color)
        .text_size(px(13.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.0))
        .child(div().child(SharedString::from(status_line)))
        .child(
            div()
                .id("debug-session-notice-finish")
                .role(gpui::Role::Button)
                .underline()
                .when(!busy, |d| {
                    d.cursor_pointer().on_click(move |_, _, _| {
                        push_event(
                            &eq_finish,
                            AppEvent::SettingsDomainEvent(
                                settings_controller::Event::FinishDebugFromNotice,
                            ),
                        );
                    })
                })
                .when(busy, |d| d.opacity(0.6))
                .child(if busy { "正在导出…" } else { "结束并导出" }),
        );

    if let Some(detail) = detail_line {
        card = card.child(
            div()
                .w_full()
                .text_size(px(11.5))
                .opacity(0.86)
                .child(SharedString::from(detail)),
        );
    }

    Some(card.into_any_element())
}
