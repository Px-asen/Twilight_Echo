//! Confirm the immutable physical-file selection before touching either the index or the OS.
use super::*;
use std::path::{Path, PathBuf};
use twilight_core::{
    AppCore,
    twilight_db::{
        library::TrackRecord,
        library_removal as db,
        music_preferences::exclusions::{LibraryExclusionRecord, list_exclusions},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Library,
    Trash,
}
#[derive(Clone, Debug)]
pub(crate) enum Surface {
    Confirm {
        mode: Mode,
        files: usize,
    },
    Removed {
        rows: Vec<LibraryExclusionRecord>,
    },
    Clear {
        rows: Vec<LibraryExclusionRecord>,
    },
    Report {
        message: String,
        failures: Vec<(String, String)>,
    },
}
type Recycle = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;
#[derive(Default)]
pub(crate) struct State {
    pub(crate) surface: Option<Surface>,
    pub(crate) busy: bool,
    plan: Vec<db::FileSelection>,
    selection_lease: u64,
    recent_ticket: Option<crate::provider_library::RecentTicket>,
    from_removed: bool,
    #[cfg(any(test, feature = "visual-tests"))]
    pub(crate) recycle: Option<Recycle>,
}
#[derive(Default)]
struct Outcome {
    warnings: Vec<String>,
    removed: usize,
    revision: Option<i64>,
    failures: Vec<(String, String)>,
}
fn authorized(scanner: &twilight_core::LibraryScanner, roots: &[PathBuf], path: &Path) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(
        path.is_absolute() && scanner.is_supported_audio_path(path),
        "不是本地音频文件"
    );
    let file = std::fs::canonicalize(path)?;
    anyhow::ensure!(
        file.is_file() && scanner.is_supported_audio_path(&file),
        "不是本地音频文件"
    );
    anyhow::ensure!(
        roots.iter().any(|root| file.starts_with(root)),
        "音频文件不在已授权目录内"
    );
    Ok(file)
}
fn execute(
    core: &AppCore,
    mode: Mode,
    files: Vec<db::FileSelection>,
    recycle: Recycle,
) -> anyhow::Result<Outcome> {
    let mut out = Outcome::default();
    let settings = core.settings().snapshot();
    if mode == Mode::Library {
        for batch in files.chunks(200) {
            match db::exclude_batch(core.db(), batch) {
                Ok(results) => {
                    for (file, result) in batch.iter().zip(results) {
                        match result {
                            Ok(n) => out.removed += n,
                            Err(e) => out.failures.push((file.path.clone(), e)),
                        }
                    }
                }
                Err(e) => out
                    .failures
                    .extend(batch.iter().map(|f| (f.path.clone(), e.to_string()))),
            }
        }
        if out.removed > 0 {
            if let Err(e) = core.scan_service().sync_exclusions() {
                out.warnings.push(format!("同步目录监控失败：{e}"));
            }
        }
        return Ok(out);
    }
    let mut roots = settings
        .library_folders
        .iter()
        .map(Path::new)
        .filter(|p| p.is_absolute())
        .filter_map(|p| p.canonicalize().ok())
        .filter(|p| p.is_dir())
        .collect::<Vec<_>>();
    // The audio-file grant is limited to managed subdirectories, not the cache root itself.
    if let Ok(cache) = Path::new(&settings.music_cache_path).canonicalize() {
        for name in [
            "renderer-cache",
            "audio-engine-cache",
            "ncm-cache",
            "network-cache",
            "cover-cache",
        ] {
            if let Ok(dir) = cache.join(name).canonicalize()
                && dir.is_dir()
                && dir.starts_with(&cache)
            {
                roots.push(dir);
            }
        }
    }
    for f in files {
        let r = (|| -> anyhow::Result<usize> {
            let path = authorized(core.scanner(), &roots, Path::new(&f.path))?;
            db::claim(core.db(), &f)?;
            // The engine may hold the next (preloaded) source as well as the current one.
            let matches_path = |raw: &str| {
                let a = twilight_core::twilight_db::identity::normalize_portable_library_path(raw);
                a.eq_ignore_ascii_case(&f.path)
            };
            let playback = core.playback();
            let current_local = playback
                .snapshot()
                .window
                .and_then(|w| w.current)
                .and_then(|r| r.track)
                .is_some_and(|r| r.source == "local" && matches_path(&r.portable_path));
            let held = playback.native().is_some_and(|stack| {
                stack.engine.playback_info().is_ok_and(|i| {
                    matches_path(&i.source)
                        || i.upcoming_track.is_some_and(|q| matches_path(&q.source))
                }) || stack
                    .engine
                    .upcoming_track_json()
                    .ok()
                    .and_then(|j| {
                        serde_json::from_str::<twilight_core::tae::types::QueueItem>(&j).ok()
                    })
                    .is_some_and(|q| matches_path(&q.source))
            });
            let release = if current_local || held {
                playback.stop().map(|_| ()).map_err(|e| e.to_string())
            } else {
                Ok(())
            };
            let result = db::recycle_claimed(core.db(), &f, |raw| {
                release?;
                // A directory junction could have changed since preparation.
                let current = authorized(core.scanner(), &roots, raw).map_err(|e| e.to_string())?;
                if current != path {
                    return Err("文件位置已变化，请刷新后重试".into());
                }
                recycle(&current)
            })?;
            result.map_err(anyhow::Error::msg)
        })();
        match r {
            Ok(n) => out.removed += n,
            Err(e) => out.failures.push((f.path, e.to_string())),
        }
    }
    if out.removed > 0 {
        if let Err(e) = core.scan_service().sync_exclusions() {
            out.warnings.push(format!("同步目录监控失败：{e}"));
        }
    }
    Ok(out)
}
#[cfg(windows)]
fn system_recycle(path: &Path) -> Result<(), String> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            UI::Shell::{
                FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_EARLYFAILURE,
                FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
                SHCreateItemFromParsingName,
            },
        },
        core::HSTRING,
    };
    let run = || -> anyhow::Result<()> {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOF_NOERRORUI
                    | FOF_NOCONFIRMATION
                    | FOF_SILENT
                    | FOFX_EARLYFAILURE,
            )?;
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
            op.DeleteItem(&item, None)?;
            op.PerformOperations()?;
            anyhow::ensure!(
                !op.GetAnyOperationsAborted()?.as_bool(),
                "系统回收站操作未完成"
            );
        }
        Ok(())
    };
    for delay in [0, 75, 200, 500, 1000] {
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        match run() {
            Ok(()) => return Ok(()),
            Err(e) => {
                // Only retry a temporary sharing/lock violation. Cancellation or an ambiguous
                // outcome must never delete a different item that appears later at this path.
                let transient = e
                    .downcast_ref::<windows::core::Error>()
                    .is_some_and(|e| matches!(e.code().0 as u32, 0x80070020 | 0x80070021));
                if !transient || delay == 1000 || !path.is_file() {
                    return Err(e.to_string());
                }
            }
        }
    }
    unreachable!()
}
#[cfg(not(windows))]
fn system_recycle(_: &Path) -> Result<(), String> {
    Err("当前平台未接入系统回收站".into())
}

impl TwilightDesktopApp {
    pub(crate) fn start_library_removal(
        &mut self,
        mode: Mode,
        tracks: &[TrackRecord],
        cx: &mut Context<Self>,
    ) {
        if self.removal.busy || self.removal.surface.is_some() {
            return;
        }
        self.removal.recent_ticket=None;
        let Some(rt) = &self.runtime else { return };
        match db::capture(rt.app().db(), tracks) {
            Ok(files) if !files.is_empty() => {
                self.removal.surface = Some(Surface::Confirm {
                    mode,
                    files: files.len(),
                });
                self.removal.plan = files;
                self.removal.from_removed = false;
                self.removal.selection_lease = self.local_pages.read(cx).selection.lease_id;
            }
            Ok(_) => return,
            Err(e) => {
                self.removal.surface = Some(Surface::Report {
                    message: e.to_string(),
                    failures: vec![],
                })
            }
        }
        cx.notify();
    }
    pub(crate) fn start_recent_removal(&mut self,mode:Mode,tracks:&[TrackRecord],ticket:crate::provider_library::RecentTicket,cx:&mut Context<Self>){
        if self.removal.busy||self.removal.surface.is_some(){return;}
        self.start_library_removal(mode,tracks,cx);
        if matches!(self.removal.surface,Some(Surface::Confirm{..})){self.removal.recent_ticket=Some(ticket);}
    }
    pub(crate) fn open_removed_records(&mut self, cx: &mut Context<Self>) {
        if self.removal.busy {
            return;
        }
        let Some(rt) = &self.runtime else { return };
        self.removal.from_removed = false;
        self.removal.surface = Some(match list_exclusions(rt.app().db()) {
            Ok(rows) => Surface::Removed { rows },
            Err(e) => Surface::Report {
                message: e.to_string(),
                failures: vec![],
            },
        });
        cx.notify()
    }
    pub(crate) fn removal_cancel(&mut self, cx: &mut Context<Self>) {
        if self.removal.busy {
            return;
        }
        if matches!(self.removal.surface, Some(Surface::Clear { .. })) || self.removal.from_removed
        {
            self.open_removed_records(cx);
        } else {
            self.removal.surface = None;
            self.removal.plan.clear();
            cx.notify();
        }
    }
    pub(crate) fn removal_request_clear(&mut self, cx: &mut Context<Self>) {
        if let Some(Surface::Removed { rows }) = &self.removal.surface
            && !self.removal.busy
            && !rows.is_empty()
        {
            self.removal.surface = Some(Surface::Clear { rows: rows.clone() });
            cx.notify();
        }
    }
    pub(crate) fn removal_restore(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        if self.removal.busy {
            return;
        }
        if let Some(Surface::Removed { rows }) = &self.removal.surface {
            self.settle_exclusions(rows.clone(), paths, true, cx);
        }
    }
    fn settle_exclusions(
        &mut self,
        rows: Vec<LibraryExclusionRecord>,
        paths: Vec<String>,
        scan: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let res = (|| -> anyhow::Result<String> {
            let count = db::clear_records(rt.app().db(), &rows, &paths)?;
            rt.app()
                .scan_service()
                .sync_exclusions()
                .map_err(|e| anyhow::anyhow!("已清除 {count} 条移除记录，目录监控更新失败：{e}"))?;
            if scan && count > 0 {
                rt.app()
                    .scan_service()
                    .scan_configured(ScanMode::Full)
                    .map_err(|e| anyhow::anyhow!("已恢复 {count} 个排除项，扫描未启动：{e}"))?;
                return Ok(format!("已恢复 {count} 个排除项，正在重新扫描"));
            }
            Ok(format!("已清除 {count} 条移除记录"))
        })();
        self.removal.from_removed = false;
        match res {
            Ok(message) => {
                self.local_pages.update(cx, |v, cx| {
                    v.model.catalog_notice = message;
                    cx.notify();
                });
                self.removal.surface = match list_exclusions(rt.app().db()) {
                    Ok(rows) if rows.is_empty() => None,
                    Ok(rows) => Some(Surface::Removed { rows }),
                    Err(e) => {
                        self.removal.from_removed = true;
                        Some(Surface::Report {
                            message: e.to_string(),
                            failures: vec![],
                        })
                    }
                };
            }
            Err(e) => {
                self.removal.from_removed = true;
                self.removal.surface = Some(Surface::Report {
                    message: e.to_string(),
                    failures: vec![],
                });
            }
        }
        self.refresh_library(cx);
        cx.notify();
    }
    pub(crate) fn removal_accept(&mut self, cx: &mut Context<Self>) {
        if self.removal.busy {
            return;
        }
        if let Some(Surface::Clear { rows }) = &self.removal.surface {
            let paths = rows.iter().map(|r| r.path.clone()).collect();
            self.settle_exclusions(rows.clone(), paths, false, cx);
            return;
        }
        let Some(Surface::Confirm { mode, .. }) = self.removal.surface else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.removal.busy = true;
        let files = std::mem::take(&mut self.removal.plan);
        let recycle: Recycle = Arc::new(system_recycle);
        #[cfg(any(test, feature = "visual-tests"))]
        let recycle = self.removal.recycle.clone().unwrap_or(recycle);
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let core = rt.app().clone();
                    let (outcome, warning) = rt
                        .app()
                        .scan_service()
                        .maintain_files(move || execute(&core, mode, files, recycle))?;
                    let mut out = outcome?;
                    if out.removed > 0 {
                        out.revision = twilight_core::twilight_db::library::get_browse_revision(
                            rt.app().db(), "library",
                        ).ok();
                    }
                    if let Some(warning) = warning {
                        out.warnings.push(warning);
                    }
                    Ok::<_, anyhow::Error>(out)
                })
                .await;
            let _ = weak.update(cx, |v, cx| {
                v.removal.busy = false;
                let label = if mode == Mode::Library {
                    "从音乐库移除"
                } else {
                    "移到回收站"
                };
                let recent_ticket=v.removal.recent_ticket.take();
                let applied = result.as_ref().is_ok_and(|out| out.removed > 0);
                let revision = result.as_ref().ok().and_then(|out| out.revision);
                let (message, failures, success) = match result {
                    Ok(out) => {
                        let failure_count = out.failures.len();
                        let message = if failure_count == 0 {
                            format!("{label} {} 首", out.removed)
                        } else {
                            format!("{label} {} 首，{failure_count} 项失败", out.removed)
                        };
                        if applied && recent_ticket.is_none() && v.local_pages.read(cx).selection.lease_id == v.removal.selection_lease {
                            v.local_pages.update(cx, |p, cx| {
                                p.selection.clear();
                                cx.notify();
                            });
                        }
                        let message = std::iter::once(message)
                            .chain(out.warnings)
                            .collect::<Vec<_>>()
                            .join("；");
                        let success = out.failures.is_empty();
                        (message, out.failures, success)
                    }
                    Err(e) => (format!("{label}失败：{e}"), vec![], false),
                };
                if let Some(ticket)=recent_ticket {
                    v.provider_library.update(cx,|lib,cx|lib.finish_recent_removal(&ticket,message.clone(),applied,cx));
                } else {
                    v.local_pages.update(cx, |p, cx| {
                        p.model.catalog_notice = message.clone();
                        cx.notify();
                    });
                }
                v.removal.surface = (!success).then_some(Surface::Report { message, failures });
                if applied && v.local_pages.read(cx).model.route == LocalPageRoute::SongList {
                    v.refresh_after_removal(revision, cx);
                } else {
                    v.refresh_library_preserving_selection(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::{Mode, execute};
    use std::{
        fs,
        path::Path,
        sync::{Arc, Mutex},
    };
    use twilight_core::{
        AppCore, AppCorePaths,
        twilight_db::{
            library::{TrackInput, get_track_by_id, upsert_tracks},
            library_removal::capture,
            music_preferences::exclusions::list_exclusions,
        },
    };
    #[test]
    fn partial_recycle_moves_only_authorized_regular_audio_and_keeps_failed_tracks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("granted");
        fs::create_dir(&root).unwrap();
        let paths = [
            root.join("disc.flac"),
            root.join("locked.flac"),
            root.join("not-a-file.wav"),
            temp.path().join("outside.wav"),
        ];
        for (i, p) in paths.iter().enumerate() {
            if i == 2 {
                fs::create_dir(p).unwrap()
            } else {
                fs::write(p, b"disposable audio").unwrap()
            }
        }
        let app = AppCore::bootstrap(
            AppCorePaths::isolated(temp.path().join("profile")),
            None,
            false,
        )
        .unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.library_folders = vec![root.to_string_lossy().into_owned()]
        })
        .unwrap();
        let make = |id: &str, p: &Path| TrackInput {
            id: id.into(),
            source: "local".into(),
            file_path: p.to_string_lossy().into(),
            title: id.into(),
            artist: "Quartet".into(),
            ..Default::default()
        };
        upsert_tracks(
            app.db(),
            &[
                make("first", &paths[0]),
                make("sibling", &paths[0]),
                make("busy", &paths[1]),
                make("dir", &paths[2]),
                make("outside", &paths[3]),
            ],
        )
        .unwrap();
        let chosen = ["first", "busy", "dir", "outside"]
            .map(|id| get_track_by_id(app.db(), id).unwrap().unwrap());
        let plan = capture(app.db(), &chosen).unwrap();
        let receiver = temp.path().join("in-memory-receiver.bin");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let sink = Arc::new(move |p: &Path| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            seen.lock().unwrap().push(name.clone());
            if name == "disc.flac" {
                fs::rename(p, &receiver).map_err(|e| e.to_string())
            } else {
                Err("文件被占用".into())
            }
        });
        let result = execute(&app, Mode::Trash, plan, sink).unwrap();
        assert_eq!(result.removed, 2);
        assert_eq!(result.failures.len(), 3);
        assert_eq!(*calls.lock().unwrap(), ["disc.flac", "locked.flac"]);
        for id in ["first", "sibling"] {
            assert!(get_track_by_id(app.db(), id).unwrap().is_none())
        }
        for id in ["busy", "dir", "outside"] {
            assert!(get_track_by_id(app.db(), id).unwrap().is_some())
        }
        assert_eq!(list_exclusions(app.db()).unwrap().len(), 1);
        assert!(paths[1].exists() && paths[2].is_dir() && paths[3].is_file());
    }
}
