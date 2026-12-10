//! Service state mapped to native settings controls; no independently writable UI job state.

use twilight_core::scanner::ScanPhase;
use twilight_core::{AppCore, ScanJobSnapshot, ScanJobState};
use twilight_ui::workspaces::SettingsPageModel;
use twilight_ui::workspaces::settings_workspace::{LibraryScanViewModel, LibraryWatchViewModel};

pub fn project_scan(scan: &ScanJobSnapshot, model: &mut SettingsPageModel) {
    use ScanJobState::*;
    model.library_scan_busy = scan.state.is_active();
    model.library_scan_status = match scan.state {
        Idle => "尚未开始扫描".into(),
        PauseRequested => "正在暂停，等待当前批次结束…".into(),
        Paused => "扫描已暂停".into(),
        Cancelling => "正在取消，等待当前批次结束…".into(),
        Interrupting => "正在保存扫描进度…".into(),
        Interrupted => "上次扫描中断；继续扫描将重新检查文件并保留已入库内容".into(),
        Cancelled if scan.reset_epoch > 0 && scan.roots.is_empty() => {
            "媒体库索引已重置；可通过完整重扫重新建立".into()
        }
        Cancelled => "扫描已取消，已入库的歌曲已保留".into(),
        Completed => format!(
            "扫描完成：检查 {} 个文件，入库 {} 首，移除 {} 首",
            scan.progress.checked_files, scan.progress.persisted_tracks, scan.removed_tracks
        ),
        Failed => "扫描失败，可重新扫描".into(),
        Running => match scan.progress.phase {
            ScanPhase::Discovering => {
                format!("正在查找音乐文件：已发现 {} 个", scan.progress.total_files)
            }
            ScanPhase::Parsing => format!(
                "正在解析元数据：{} / {} 个文件",
                scan.progress.checked_files, scan.progress.total_files
            ),
            ScanPhase::Writing => "正在写入媒体库…".into(),
            ScanPhase::Reconciling => "正在检查已移除的文件…".into(),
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
                    "已关闭 · 无"
                } else if status.is_some_and(|s| s.active) {
                    "监听中 · 实时监听"
                } else {
                    "监听失败 · 定时检查"
                }
                .into(),
                times: format!(
                    "事件 {} · 检查 {}",
                    time(status.and_then(|s| s.last_event_at_ms)),
                    time(status.and_then(|s| s.last_reconcile_at_ms))
                ),
                error: status.and_then(|s| s.last_error.clone()),
            }
        })
        .collect();
}
