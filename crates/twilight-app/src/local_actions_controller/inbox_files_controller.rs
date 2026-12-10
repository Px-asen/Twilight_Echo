//! File inbox jobs keep their source snapshot and explicit selection through async work.
use super::maintenance::MaintenanceEvent;
use crate::app_controller::*;
use twilight_core::maintenance::scan_duplicates;
use twilight_core::twilight_db::inbox_files::{self, View};
use twilight_core::twilight_db::{
    inbox_store::{InboxKind, InboxStatus},
    library,
};
use twilight_core::twilight_media::duplicates::DuplicateDetectionOptions;
use twilight_pages::dialogs::inbox_files::{self as ui, Action, Model, Row};

#[derive(Default)]
pub(super) struct State {
    pub view: Option<View>,
    pub generation: u64,
    pub rescan_job: Option<u64>,
}
#[derive(Clone, Debug)]
pub enum Event {
    Loaded {
        generation: u64,
        result: Result<View, String>,
        notice: String,
    },
    Marked {
        generation: u64,
        result: Result<(View, Option<String>), String>,
    },
}
fn row(index: usize, issue: &inbox_files::Issue) -> Row {
    let text = |k| issue.track[k].as_str().unwrap_or("").to_string();
    Row {
        index,
        kind: issue.kind,
        id: text("id"),
        title: text("title"),
        artist: text("artist"),
        album: text("album"),
        reason: issue.reason.clone(),
    }
}
impl TwilightDesktopApp {
    pub(super) fn refresh_inbox_files_if_changed(&mut self, cx: &mut Context<Self>) {
        let h = self.dialogs_host.read(cx);
        let visible = h.model.active_dialog == Some(DialogKind::LibraryInbox)
            || h.model.versions.embedded
                == Some(twilight_pages::version_manager::EmbeddedHost::LibraryInbox)
                && h.model.active_dialog == Some(DialogKind::MusicVersions);
        if !visible
            || h.model.file_tags.is_some()
            || h.model.maintenance.files.loading
            || h.model.maintenance.files.marking
        {
            return;
        }
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        let changed = self
            .local_domain
            .maintenance
            .files
            .view
            .as_ref()
            .is_some_and(|v| {
                library::get_browse_revision(rt.app().db(), "library")
                    .ok()
                    .is_some_and(|revision| revision != v.library_revision)
            });
        let scan = rt.app().scan_service().snapshot();
        let had_rescan = self.local_domain.maintenance.files.rescan_job.is_some();
        let done = had_rescan && !scan.state.is_active();
        if done {
            self.local_domain.maintenance.files.rescan_job = None;
        }
        self.dialogs_host.update(cx, |h, cx| {
            let m = &mut h.model.maintenance.files;
            if m.rescanning != scan.state.is_active() {
                m.rescanning = scan.state.is_active();
                cx.notify();
            }
            if done {
                if let Some(error) = scan.error {
                    m.error = error;
                } else {
                    m.notice = "重扫已返回；后台补全进度可在设置的曲库管理查看。".into();
                }
                cx.notify();
            }
        });
        if changed {
            self.load_inbox_files(false, cx);
            self.dialogs_host.update(cx, |h, cx| {
                h.model.maintenance.files.notice =
                    "曲库已更新，问题已刷新；重复结果需重新检查。".into();
                cx.notify();
            });
        }
    }
    pub(crate) fn ensure_inbox_files(&mut self, cx: &mut Context<Self>) {
        if self.local_domain.maintenance.files.view.is_none() && !self.dialogs_host.read(cx).model.maintenance.files.loading {
            self.load_inbox_files(false, cx);
        }
    }
    pub(super) fn reset_inbox_files(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.local_domain.maintenance.files;
        state.generation = state.generation.wrapping_add(1);
        state.view = None;
        state.rescan_job = None;
        self.dialogs_host.update(cx, |h, cx| {
            h.model.maintenance.files = Model::default();
            cx.notify()
        });
    }
    fn publish_inbox_files(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.local_domain.maintenance.files.view.as_ref() else {
            return;
        };
        self.dialogs_host.update(cx, |h, cx| {
            let m = &mut h.model.maintenance.files;
            let indexes = view.filtered(m.kind, m.status);
            m.total = indexes.len();
            m.page = m.page.min(m.total.saturating_sub(1) / 50);
            m.rows = indexes
                .into_iter()
                .skip(m.page * 50)
                .take(50)
                .map(|i| row(i, &view.items[i]))
                .collect();
            m.counts = view.counts(m.status);
            let visible = |i: usize| m.rows.iter().any(|r| r.index == i);
            let inspected = m
                .inspected_index
                .filter(|i| visible(*i))
                .or_else(|| m.selected.iter().copied().find(|i| visible(*i)));
            m.inspected = inspected.and_then(|i| m.rows.iter().find(|r| r.index == i).cloned());
            cx.notify();
        });
    }
    pub(super) fn load_inbox_files(&mut self, detect: bool, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let state = &mut self.local_domain.maintenance.files;
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        self.dialogs_host.update(cx, |h, cx| {
            let m = &mut h.model.maintenance.files;
            m.loading = true;
            m.detecting = detect;
            m.error.clear();
            m.selected.clear();
            m.inspected = None;
            m.inspected_index = None;
            cx.notify()
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                if detect {
                    let revision = library::get_browse_revision(rt.app().db(), "library")
                        .map_err(|e| e.to_string())?;
                    let report = scan_duplicates(
                        rt.app(),
                        DuplicateDetectionOptions {
                            hash_concurrency: 4,
                            compute_missing_hashes: true,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                    let evidence =
                        serde_json::to_value(&report.result).map_err(|e| e.to_string())?;
                    let view = inbox_files::read(rt.app().db(), Some((revision, &evidence)))
                        .map_err(|e| e.to_string())?;
                    let notice = if report.result.content_hash_unavailable_ids.is_empty() {
                        format!("检查完成，发现 {} 组候选。", report.group_count)
                    } else {
                        format!(
                            "{} 个文件无法读取完整 hash；其余证据仍可复核。",
                            report.result.content_hash_unavailable_ids.len()
                        )
                    };
                    Ok((view, notice))
                } else {
                    inbox_files::read(rt.app().db(), None)
                        .map(|view| (view, String::new()))
                        .map_err(|e| e.to_string())
                }
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            let (result, notice) = match result {
                Ok((view, notice)) => (Ok(view), notice),
                Err(e) => (Err(e), String::new()),
            };
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(super::Event::Maintenance(MaintenanceEvent::Files(
                    Event::Loaded {
                        generation,
                        result,
                        notice,
                    },
                ))),
            );
        })
        .detach();
    }
    pub(super) fn handle_inbox_files(&mut self, action: Action, cx: &mut Context<Self>) {
        let m = &self.dialogs_host.read(cx).model.maintenance.files;
        if m.marking || m.loading {
            return;
        }
        match action {
            Action::Refresh => {
                self.load_inbox_files(false, cx);
                return;
            }
            Action::Detect => {
                if !m.detecting {
                    self.load_inbox_files(true, cx)
                }
                return;
            }
            Action::Rescan => {
                if m.rescanning {
                    return;
                }
                let result = self
                    .runtime
                    .as_ref()
                    .ok_or_else(|| "音乐库未连接".to_string())
                    .and_then(|r| {
                        r.app()
                            .scan_service()
                            .scan_configured(twilight_core::ScanMode::Full)
                            .map_err(|e| e.to_string())
                    });
                if let Ok(job) = &result {
                    self.local_domain.maintenance.files.rescan_job = Some(*job);
                }
                self.dialogs_host.update(cx, |h, cx| {
                    let m = &mut h.model.maintenance.files;
                    match result {
                        Ok(_) => {
                            m.rescanning = true;
                            m.notice = "重扫已返回；后台补全进度可在设置的曲库管理查看。".into();
                            m.error.clear()
                        }
                        Err(e) => m.error = e,
                    }
                    cx.notify()
                });
                return;
            }
            Action::EditSelected => {
                self.open_file_tags_from_inbox(cx);
                return;
            }
            Action::Mark(status) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let Some(mut view) = self.local_domain.maintenance.files.view.clone() else {
                    return;
                };
                let indexes = m.selected.clone();
                if indexes.is_empty() {
                    return;
                }
                let generation = self.local_domain.maintenance.files.generation;
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.maintenance.files.marking = true;
                    cx.notify()
                });
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = tokio::task::spawn_blocking(move || {
                        let mut error = None;
                        for batch in indexes.chunks(128) {
                            match inbox_files::mark(rt.app().db(), &view, batch, status) {
                                Ok(next) => view = next,
                                Err(e) => {
                                    error = Some(e.to_string());
                                    break;
                                }
                            }
                        }
                        (view, error)
                    })
                    .await
                    .map_err(|e| e.to_string());
                    push_event(
                        &queue,
                        AppEvent::LocalDomainEvent(super::Event::Maintenance(
                            MaintenanceEvent::Files(Event::Marked { generation, result }),
                        )),
                    );
                })
                .detach();
                return;
            }
            _ => {}
        }
        self.dialogs_host.update(cx, |h, cx| {
            let m = &mut h.model.maintenance.files;
            match action {
                Action::Optional => {
                    m.optional = !m.optional;
                    m.kind = if m.optional {
                        None
                    } else {
                        Some(InboxKind::Enrichment)
                    };
                    m.status = InboxStatus::Pending;
                    m.page = 0;
                    m.selected.clear();
                    m.inspected = None;
                    m.inspected_index = None
                }
                Action::Kind(k) => {
                    m.kind = ui::parse_kind(&k);
                    m.menu = None;
                    m.page = 0;
                    m.selected.clear();
                    m.inspected = None;
                    m.inspected_index = None
                }
                Action::Status(s) => {
                    m.status = InboxStatus::parse(&s).unwrap_or(InboxStatus::Pending);
                    m.menu = None;
                    m.page = 0;
                    m.selected.clear();
                    m.inspected = None;
                    m.inspected_index = None
                }
                Action::Menu(menu) => m.menu = menu,
                Action::Inspect(i) => m.inspected_index = Some(i),
                Action::Toggle(i) => {
                    if let Some(at) = m.selected.iter().position(|v| *v == i) {
                        m.selected.remove(at);
                    } else if let Some(r) = m.rows.iter().find(|r| r.index == i) {
                        m.selected.push(i);
                        m.inspected_index = Some(r.index)
                    }
                }
                Action::SelectPage => {
                    for r in &m.rows {
                        if !m.selected.contains(&r.index) {
                            m.selected.push(r.index)
                        }
                    }
                }
                Action::Clear => {
                    m.selected.clear();
                }
                Action::Page(page) => m.page = page,
                _ => {}
            }
            cx.notify()
        });
        self.publish_inbox_files(cx);
    }
    pub(super) fn finish_inbox_files(&mut self, event: Event, cx: &mut Context<Self>) {
        let current = &self.dialogs_host.read(cx).model;
        if current.active_dialog != Some(DialogKind::LibraryInbox)
            && !(current.active_dialog == Some(DialogKind::MusicVersions)
                && current.versions.embedded
                    == Some(twilight_pages::version_manager::EmbeddedHost::LibraryInbox))
        {
            return;
        }
        let (generation, result, notice, marked, mark_error) = match event {
            Event::Loaded {
                generation,
                result,
                notice,
            } => (generation, result, notice, false, None),
            Event::Marked { generation, result } => (
                generation,
                result
                    .as_ref()
                    .map(|(view, _)| view.clone())
                    .map_err(Clone::clone),
                "整理状态已保存；标记已处理不会修改歌曲或文件。".into(),
                result.as_ref().is_ok_and(|(_, error)| error.is_none()),
                result.ok().and_then(|(_, error)| error),
            ),
        };
        if generation != self.local_domain.maintenance.files.generation {
            return;
        }
        match result {
            Ok(view) => {
                self.local_domain.maintenance.files.view = Some(view);
                self.dialogs_host.update(cx, |h, cx| {
                    let m = &mut h.model.maintenance.files;
                    if m.detecting {
                        m.kind = Some(InboxKind::Duplicate);
                        m.page = 0
                    }
                    m.loading = false;
                    m.detecting = false;
                    m.marking = false;
                    if !notice.is_empty() {
                        m.notice = notice;
                    }
                    m.error = mark_error.unwrap_or_default();
                    if marked {
                        m.selected.clear();
                        m.inspected = None
                    }
                    cx.notify()
                });
                self.publish_inbox_files(cx)
            }
            Err(error) => self.dialogs_host.update(cx, |h, cx| {
                let m = &mut h.model.maintenance.files;
                m.loading = false;
                m.detecting = false;
                m.marking = false;
                m.error = error;
                cx.notify()
            }),
        }
    }
}
