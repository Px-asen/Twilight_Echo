//! UI edits and selections are transient. Only an explicitly confirmed database preview writes.
use super::*;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use twilight_core::twilight_db::{
    self as db,
    version_catalog::{self as catalog, Catalog, DetailRow, Page, Row},
    version_rules::Scope,
    version_store::{self, Preview},
};
use twilight_pages::version_manager::{EmbeddedHost, Intent, Model, OPS};
/// Resolves the canonical `Scope::Tracks` source key matching `version_catalog::Catalog::load`.
/// Produces `["local", normalized_lowercase_path, subTrack, cueRange]` for local tracks and
/// `[provider, id]` for streaming tracks, returning `None` if the track is not in the library.
pub(super) fn canonical_track_source_key(db: &db::TwilightDb, track_id: &str) -> Option<String> {
    if track_id.trim().is_empty() {
        return None;
    }
    let track = db::library::get_track_by_id(db, track_id).ok().flatten()?;
    db.read(|conn| {
        let value = db::music_search::track_data(conn, &track)?;
        db::playlist_migration::source_key(&value)
    })
    .ok()
}

#[derive(Default)]
pub(super) struct State {
    model: Model,
    index: Option<Arc<Catalog>>,
    draft: Option<Preview>,
    changes: Vec<(String, String, String)>,
    related: Option<Arc<HashSet<String>>>,
    job: u64,
    cancel: Option<Arc<AtomicBool>>,
}
impl State {
    pub(super) fn returns_to_release(&self) -> bool {
        self.model.from_release
    }
    pub(super) fn saving(&self) -> bool {
        self.model.saving
    }
    fn cancel(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Release)
        }
        self.job += 1;
    }
    pub(super) fn clear(&mut self) {
        self.cancel();
        *self = Self {
            job: self.job,
            ..Default::default()
        };
    }
    fn invalidate_preview(&mut self) {
        self.draft = None;
        self.changes.clear();
        self.model.preview.clear();
        self.model.changes.clear();
        self.model.changes_total = 0;
        self.model.changes_page = 0;
    }
    fn show_changes(&mut self, p: usize) {
        let m = &mut self.model;
        m.changes_page = p;
        m.changes_total = self.changes.len();
        m.changes = self.changes.iter().skip(p * 50).take(50).cloned().collect();
    }
}
#[derive(Debug, Clone)]
pub enum Outcome {
    Loaded(Arc<Catalog>),
    Listed(Page<Row>),
    Prepared(Preview, String, Vec<(String, String, String)>),
    Saved,
    Played,
    Details(Row, Page<DetailRow>),
}
#[derive(Debug, Clone)]
pub struct Event {
    job: u64,
    result: Result<Outcome, String>,
}
impl TwilightDesktopApp {
    pub(super) fn close_embedded_versions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.versions.saving() {
            return true;
        }
        let origin = self.versions.model.embedded;
        match origin {
            Some(EmbeddedHost::TrackInfo) => {
                self.versions.clear();
                let Some(rt) = self.runtime.clone() else {
                    return false;
                };
                self.dialogs_host.update(cx, |h, cx| {
                    let s = &h.model.track_info.recording.selection;
                    h.model.track_info.recording =
                        twilight_core::recording_editor::RecordingEditor::open(
                            rt.app().db(),
                            &s.provider,
                            &s.track,
                        );
                    h.model.active_dialog = Some(DialogKind::TrackInfo);
                    h.track_info_resume_versions = true;
                    cx.notify();
                });
                self.sync_recording_personal(cx);
                self.open_track_metadata(cx);
                true
            }
            Some(EmbeddedHost::LibraryInbox) => {
                self.versions.clear();
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.active_dialog = Some(DialogKind::LibraryInbox);
                    h.model.maintenance.active_section = "files".into();
                    cx.notify();
                });
                self.ensure_inbox_files(cx);
                true
            }
            None => false,
        }
    }
    pub(super) fn open_track_info_versions(&mut self, cx: &mut Context<Self>) {
        let h = self.dialogs_host.read(cx);
        let s = &h.model.track_info.recording.selection;
        let selected = if s.provider == "local" {
            self.runtime
                .as_ref()
                .and_then(|r| canonical_track_source_key(r.app().db(), &s.track))
        } else {
            h.model.track_info.version_source_key.clone()
        };
        let query = h.model.track_editor.title.clone();
        self.versions.clear();
        self.versions.model = Model {
            scope: Scope::Tracks,
            query,
            selected: selected.into_iter().collect(),
            embedded: Some(EmbeddedHost::TrackInfo),
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            h.track_exploration = None;
            cx.notify();
        });
        self.load_versions(cx);
    }
    pub(super) fn open_inbox_versions(&mut self, cx: &mut Context<Self>) {
        self.versions.clear();
        self.versions.model = Model {
            embedded: Some(EmbeddedHost::LibraryInbox),
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            h.model.maintenance.active_section = "versions".into();
            cx.notify();
        });
        self.load_versions(cx);
    }
    pub(super) fn leave_inbox_versions_section(&mut self, cx: &mut Context<Self>) {
        if self.versions.model.embedded == Some(EmbeddedHost::LibraryInbox) {
            self.versions.clear();
            self.dialogs_host.update(cx, |h, cx| {
                h.model.active_dialog = Some(DialogKind::LibraryInbox);
                cx.notify();
            });
        }
    }
    fn publish_versions(&mut self, cx: &mut Context<Self>) {
        let m = &self.versions.model;
        self.dialogs_host.update(cx, |h, cx| {
            h.model.versions = m.clone();
            cx.notify()
        });
    }
    pub(super) fn open_release_version_manager(&mut self, cx: &mut Context<Self>) {
        self.versions.clear();
        self.versions.model.scope = Scope::Albums;
        self.versions.model.from_release = true;
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            cx.notify()
        });
        self.load_versions(cx);
    }
    pub(super) fn open_album_versions(&mut self, cx: &mut Context<Self>) {
        let page = &self.local_pages.read(cx).model;
        let Some(album) = page
            .selected_album
            .as_ref()
            .filter(|_| page.detail_section == LibraryDetailSection::AlbumDetail)
        else {
            return;
        };
        let key = serde_json::json!(["album", "local", album.id]).to_string();
        let name = album.title.clone();
        self.versions.clear();
        self.versions.model = Model {
            scope: Scope::Albums,
            query: name,
            selected: vec![key],
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            cx.notify()
        });
        self.load_versions(cx);
    }
    pub(super) fn open_track_versions(
        &mut self,
        track_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        let selected: Vec<String> = self
            .runtime
            .as_ref()
            .and_then(|rt| canonical_track_source_key(rt.app().db(), track_id))
            .into_iter()
            .collect();
        self.versions.clear();
        self.versions.model = Model {
            scope: Scope::Tracks,
            query: title.to_string(),
            selected,
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            cx.notify()
        });
        self.load_versions(cx);
    }
    pub(super) fn open_versions_dialog(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.versions.clear();
        self.versions.model = Model {
            scope,
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::MusicVersions);
            cx.notify()
        });
        self.load_versions(cx);
    }
    fn version_job(
        &mut self,
        cx: &mut Context<Self>,
        task: impl FnOnce(Arc<AtomicBool>) -> db::DbResult<Outcome> + Send + 'static,
    ) {
        self.versions.cancel();
        let job = self.versions.job;
        let cancel = Arc::new(AtomicBool::new(false));
        self.versions.cancel = Some(cancel.clone());
        let events = self.event_queue.clone();
        self.publish_versions(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || task(cancel))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(&events, AppEvent::Versions(Box::new(Event { job, result })));
        })
        .detach();
    }
    fn load_versions(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let s = &mut self.versions;
        let previous = s.index.take();
        s.invalidate_preview();
        s.model.loading = true;
        s.model.stale = false;
        s.model.error.clear();
        s.model.rows.clear();
        s.model.detail = None;
        s.model.details.clear();
        s.model.scope_open = false;
        let scope = s.model.scope;
        self.version_job(cx, move |cancel| {
            let index = match previous.filter(|c| c.scope == scope) {
                Some(c) => c.reload(rt.app().db(), &cancel)?,
                None => Catalog::load(rt.app().db(), scope, &cancel)?,
            };
            Ok(Outcome::Loaded(Arc::new(index)))
        });
    }
    fn list_versions(&mut self, cx: &mut Context<Self>) {
        let s = &mut self.versions;
        let Some(index) = s.index.clone() else {
            self.publish_versions(cx);
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let m = &mut s.model;
        m.loading = true;
        m.error.clear();
        let q = m.query.clone();
        let p = m.page;
        let related = s.related.clone();
        self.version_job(cx, move |c| {
            index.check_current(rt.app().db())?;
            if c.load(Ordering::Acquire) {
                return Err(db::DbError::invalid_arg("已取消"));
            }
            Ok(Outcome::Listed(index.page(&q, related.as_deref(), p * 50)))
        });
    }
    pub(super) fn handle_versions(&mut self, i: Intent, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::MusicVersions) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let s = &mut self.versions;
        if s.model.saving {
            return;
        }
        if matches!(i, Intent::CloseParent) {
            self.versions.clear();
            self.dialogs_host.update(cx, |h, cx| {
                h.model.active_dialog = None;
                cx.notify();
            });
            return;
        }
        let idle = !s.model.loading && !s.model.playing;
        match i {
            Intent::Read => {
                self.load_versions(cx);
                return;
            }
            Intent::ScopeMenu(open) => s.model.scope_open = open,
            Intent::Scope(scope) => {
                s.model.scope_open = false;
                if s.model.scope != scope {
                    s.model.scope = scope;
                    s.model.selected.clear();
                    s.model.related = false;
                    s.related = None;
                    s.model.page = 0;
                    self.load_versions(cx);
                    return;
                }
            }
            Intent::Query(q) => {
                s.model.query = q;
                s.model.detail = None;
                s.model.details.clear();
                s.invalidate_preview();
                s.model.page = 0;
                self.list_versions(cx);
                return;
            }
            Intent::Label(v) => {
                s.model.label = v;
                s.invalidate_preview();
            }
            Intent::Clear => {
                s.model.selected.clear();
                s.invalidate_preview();
            }
            Intent::Toggle(k) if idle && s.model.rows.iter().any(|r| r.key == k) => {
                s.invalidate_preview();
                if let Some(i) = s.model.selected.iter().position(|s| s == &k) {
                    s.model.selected.remove(i);
                } else {
                    s.model.selected.push(k)
                }
            }
            Intent::Page(p) if idle && (p == 0 || p < s.model.total.div_ceil(50)) => {
                s.model.page = p;
                self.list_versions(cx);
                return;
            }
            Intent::Related(key) if idle => {
                let Some(idx) = &s.index else { return };
                s.related = key
                    .map(|k| Arc::new(catalog::related(idx.rules.graph.domain(s.model.scope), &k)));
                s.model.related = s.related.is_some();
                s.model.query.clear();
                s.model.page = 0;
                s.model.detail = None;
                self.list_versions(cx);
                return;
            }
            Intent::Details(None, _) => {
                s.model.detail = None;
                s.model.details.clear();
            }
            Intent::Details(Some(k), p) if idle => {
                let Some(idx) = s.index.clone() else { return };
                let Some(row) = s
                    .model
                    .rows
                    .iter()
                    .chain(s.model.detail.iter())
                    .find(|r| r.key == k)
                    .cloned()
                else {
                    return;
                };
                s.model.loading = true;
                self.version_job(cx, move |_| {
                    Ok(Outcome::Details(
                        row,
                        idx.details(rt.app().db(), &k, p * 50)?,
                    ))
                });
                return;
            }
            Intent::Prepare(op) if idle && !s.model.stale => {
                s.invalidate_preview();
                let Some(idx) = s.index.clone() else { return };
                let scope = s.model.scope;
                let visible = s.model.rows.clone();
                let keys = s.model.selected.clone();
                let label = s.model.label.clone();
                s.model.loading = true;
                s.model.error.clear();
                s.model.notice.clear();
                self.version_job(cx, move |_| {
                    idx.check_current(rt.app().db())?;
                    let draft = version_store::preview(&idx.rules, scope, op, &keys, &label)?;
                    let changes = catalog::changes(scope, draft.before(), draft.after(), &keys)
                        .into_iter()
                        .map(|(k, a, b)| {
                            let name = visible.iter().find(|r| r.key == k).map_or_else(
                                || {
                                    let title = draft
                                        .after()
                                        .domain(scope)
                                        .versions
                                        .iter()
                                        .find(|v| v.sources.contains(&k))
                                        .map_or(k.as_str(), |v| v.label.as_str());
                                    format!("{title} · 来源")
                                },
                                |r| format!("{} · {}", r.title, r.provider),
                            );
                            (name, a, b)
                        })
                        .collect();
                    Ok(Outcome::Prepared(
                        draft,
                        OPS.iter().find(|(o, _)| *o == op).unwrap().1.into(),
                        changes,
                    ))
                });
                return;
            }
            Intent::CancelPreview => s.invalidate_preview(),
            Intent::PreviewPage(p) if p == 0 || p < s.changes.len().div_ceil(50) => {
                s.show_changes(p)
            }
            Intent::Confirm if idle && !s.model.stale => {
                let Some(draft) = s.draft.clone() else { return };
                s.model.saving = true;
                s.model.error.clear();
                self.version_job(cx, move |_| {
                    version_store::confirm(rt.app().db(), &draft)?;
                    Ok(Outcome::Saved)
                });
                return;
            }
            Intent::Play if idle && !s.model.stale && s.model.selected.len() == 1 => {
                let Some(idx) = s.index.clone() else { return };
                let key = s.model.selected[0].clone();
                let seen = rt.app().playback().try_snapshot();
                s.cancel();
                let job = s.job;
                let cancel = Arc::new(AtomicBool::new(false));
                s.cancel = Some(cancel.clone());
                s.model.playing = true;
                s.model.error.clear();
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let expected = clicked_playback(&rt, seen).await;
                    let result = rt
                        .play_version_source(expected, idx, key, cancel)
                        .await
                        .map(|_| Outcome::Played)
                        .map_err(|e| e.to_string());
                    push_event(&events, AppEvent::Versions(Box::new(Event { job, result })));
                })
                .detach();
            }
            Intent::CancelPlay => {
                s.cancel();
                s.model.playing = false;
            }
            _ => return,
        }
        self.publish_versions(cx);
    }
    pub(super) fn finish_versions(&mut self, e: Event, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::MusicVersions)
            || e.job != self.versions.job
        {
            return;
        }
        let s = &mut self.versions;
        s.cancel = None;
        let was_save = s.model.saving;
        s.model.loading = false;
        s.model.saving = false;
        s.model.playing = false;
        match e.result {
            Ok(Outcome::Loaded(idx)) => {
                s.index = Some(idx);
                self.list_versions(cx);
                return;
            }
            Ok(Outcome::Listed(p)) => {
                s.model.page = p.offset / 50;
                s.model.total = p.total;
                s.model.rows = p.items;
            }
            Ok(Outcome::Details(row, p)) => {
                s.model.detail = Some(row);
                s.model.detail_page = p.offset / 50;
                s.model.detail_total = p.total;
                s.model.details = p.items;
            }
            Ok(Outcome::Prepared(draft, title, changes)) => {
                s.draft = Some(draft);
                s.changes = changes;
                s.model.preview = title;
                s.show_changes(0);
            }
            Ok(Outcome::Saved) => {
                s.model.notice = "版本关系已保存；原收藏、歌单条目和文件保持完整。".into();
                self.load_versions(cx);
                return;
            }
            Ok(Outcome::Played) => s.model.notice = "已开始播放偏好版本".into(),
            Err(msg) => {
                s.model.stale = was_save || s.index.is_none() || msg.contains("已变化");
                s.model.error = msg;
            }
        }
        self.publish_versions(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::{AppCore, AppCorePaths};

    #[test]
    fn canonical_track_source_key_matches_version_catalog_rows() {
        let dir = tempfile::tempdir().unwrap();
        let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        db::library::upsert_tracks(
            core.db(),
            &[db::library::TrackInput {
                id: "ver-track-1".into(),
                title: "Echo Signal".into(),
                artist: "Neon Horizon".into(),
                album: "Chrome Nights".into(),
                source: "local".into(),
                file_path: r"D:\Music\Chrome\01-Echo.flac".into(),
                duration: 210.0,
                ..Default::default()
            }],
        )
        .unwrap();

        let key = canonical_track_source_key(core.db(), "ver-track-1")
            .expect("must resolve canonical source key");
        assert!(
            key.starts_with(r#"["local","d:/music/chrome/01-echo.flac","#),
            "expected canonical lowercase local source_key, got {key}"
        );
        assert!(canonical_track_source_key(core.db(), "non-existent").is_none());

        let catalog = Catalog::load(core.db(), Scope::Tracks, &AtomicBool::new(false)).unwrap();
        let page = catalog.page("", None, 0);
        assert!(
            page.items.iter().any(|row| row.key == key),
            "canonical key {key} must match Catalog::load row keys: {:?}",
            page.items.iter().map(|r| &r.key).collect::<Vec<_>>()
        );

        let snap = version_store::read(core.db()).unwrap();
        let preview = version_store::preview(
            &snap,
            Scope::Tracks,
            db::version_rules::Operation::PreferSource,
            std::slice::from_ref(&key),
            "",
        )
        .unwrap();
        version_store::confirm(core.db(), &preview).unwrap();

        let reloaded = Catalog::load(core.db(), Scope::Tracks, &AtomicBool::new(false)).unwrap();
        let row = reloaded
            .page("", None, 0)
            .items
            .into_iter()
            .find(|r| r.key == key)
            .expect("row present after PreferSource confirm");
        assert!(
            row.description.contains("偏好来源"),
            "expected preferred marker in catalog description, got: {}",
            row.description
        );

        core.shutdown().unwrap();
    }
}
