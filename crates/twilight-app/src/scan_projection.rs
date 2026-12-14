//! Service state mapped to native settings controls; no independently writable UI job state.

use twilight_core::scanner::ScanPhase;
use twilight_core::{AppCore, ScanJobSnapshot, ScanJobState, pick};
use twilight_ui::{UiLocale, l, workspaces::SettingsPageModel};
use twilight_ui::workspaces::settings_workspace::{LibraryScanViewModel, LibraryWatchViewModel};

pub fn project_scan(scan: &ScanJobSnapshot, model: &mut SettingsPageModel) {
    use ScanJobState::*;
    let locale = UiLocale::from_code(&model.language_ui.locale);
    model.library_scan_busy = scan.state.is_active();
    model.library_scan_status = match scan.state {
        Idle => l(locale, "尚未开始扫描", "Scan not started").into(),
        PauseRequested => l(locale, "正在暂停，等待当前批次结束…", "Pausing after the current batch…").into(),
        Paused => l(locale, "扫描已暂停", "Scan paused").into(),
        Cancelling => l(locale, "正在取消，等待当前批次结束…", "Canceling after the current batch…").into(),
        Interrupting => l(locale, "正在保存扫描进度…", "Saving scan progress…").into(),
        Interrupted => l(locale, "上次扫描中断；继续扫描将重新检查文件并保留已入库内容",
            "Scan interrupted. Resume to recheck files and keep tracks already added.").into(),
        Cancelled if scan.reset_epoch > 0 && scan.roots.is_empty() => {
            l(locale, "媒体库索引已重置；可通过完整重扫重新建立", "Library index reset. Run a full scan to rebuild it.").into()
        }
        Cancelled => l(locale, "扫描已取消，已入库的歌曲已保留", "Scan canceled. Tracks already added are still in your library.").into(),
        Completed if locale.is_en() => format!(
            "Scan complete. Files checked: {} · Tracks indexed: {} · Tracks removed: {}",
            scan.progress.checked_files, scan.progress.persisted_tracks, scan.removed_tracks
        ),
        Completed => format!(
            "扫描完成：检查 {} 个文件，入库 {} 首，移除 {} 首",
            scan.progress.checked_files, scan.progress.persisted_tracks, scan.removed_tracks
        ),
        Failed => l(locale, "扫描失败，可重新扫描", "Scan failed. Try scanning again.").into(),
        Running => match scan.progress.phase {
            ScanPhase::Discovering if locale.is_en() => format!("Searching for music… Found: {}", scan.progress.total_files),
            ScanPhase::Discovering => {
                format!("正在查找音乐文件：已发现 {} 个", scan.progress.total_files)
            }
            ScanPhase::Parsing if locale.is_en() => format!("Reading metadata: {} / {} files", scan.progress.checked_files, scan.progress.total_files),
            ScanPhase::Parsing => format!(
                "正在解析元数据：{} / {} 个文件",
                scan.progress.checked_files, scan.progress.total_files
            ),
            ScanPhase::Writing => l(locale, "正在写入媒体库…", "Updating library…").into(),
            ScanPhase::Reconciling => l(locale, "正在检查已移除的文件…", "Checking for removed files…").into(),
        },
    };
    model.library_scan = LibraryScanViewModel {
        job_id: scan.job_id,
        can_pause: scan.state == Running,
        can_resume: matches!(scan.state, Paused | PauseRequested | Interrupted),
        can_cancel: matches!(scan.state, Running | Paused | PauseRequested | Interrupted),
        checked_files: scan.progress.checked_files,
        parsed_files: scan.progress.parsed_files,
        persisted_tracks: scan.progress.persisted_tracks,
        failed_files: scan.progress.failed_files,
        current_path: scan.progress.current_path.clone(),
        error: scan.error.clone(),
    };
}

pub fn project_watchers(core: &AppCore, model: &mut SettingsPageModel) {
    let locale = core.resolved_locale();
    let settings = core.settings().snapshot();
    let statuses = core.watcher().status();
    let time = |ms: Option<u64>| {
        ms.map(|value| {
            let local = chrono::DateTime::from_timestamp_millis(value as i64).map(|utc| {
                utc.with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string()
            });
            local.unwrap_or_else(|| "—".into())
        })
        .unwrap_or_else(|| "—".into())
    };
    model.library_watchers = settings
        .library_folders
        .iter()
        .map(|path| {
            let status = statuses
                .iter()
                .find(|s| s.root == std::path::Path::new(path));
            LibraryWatchViewModel {
                path: path.clone(),
                status: if !settings.watch_library {
                    pick(locale, "已关闭 · 无", "Off")
                } else if status.is_some_and(|s| s.active) {
                    pick(locale, "监听中 · 实时监听", "Watching in real time")
                } else {
                    pick(locale, "监听失败 · 定时检查", "Live monitoring failed · Checking periodically")
                }
                .into(),
                times: format!(
                    "{} {} · {} {}",
                    pick(locale, "事件", "Last event"),
                    time(status.and_then(|s| s.last_event_at_ms)),
                    pick(locale, "检查", "Last check"),
                    time(status.and_then(|s| s.last_reconcile_at_ms))
                ),
                error: status.and_then(|s| s.last_error.clone()),
            }
        })
        .collect();
}
