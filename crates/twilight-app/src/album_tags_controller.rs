//! Album tags have their own paged read, write receipts and retained edit. A rating
//! refresh cannot grant permission for a pending rename/delete/membership retry.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_core::twilight_db::music_tags as db;
use twilight_pages::album_rating::{
    AlbumTagsModel as Model, TagEdit, TagIntent as Intent, TagPageKind,
};
#[derive(Default)]
pub(in crate::app_controller) struct Editor {
    pub(super) view: Option<Model>,
    query: db::Query,
    epoch: u64,
    probe: Option<u64>,
    album_changed: bool,
    play: Option<Arc<AtomicBool>>,
}
impl Editor {
    pub(in crate::app_controller) fn clear(&mut self) {
        self.cancel();
        self.epoch += 1;
        self.probe = None;
        self.album_changed = false;
        self.query = Default::default();
        self.view = None;
    }
    fn cancel(&mut self) {
        if let Some(c) = self.play.take() {
            c.store(true, Ordering::Release);
        }
        if let Some(v) = &mut self.view {
            v.playing = false;
        }
    }
    fn advance(&mut self) -> u64 {
        self.epoch += 1;
        if let Some(v) = &mut self.view {
            v.generation = self.epoch;
        }
        self.epoch
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagSurface {
    Album(bool),
    Recording,
}
impl TagSurface {
    fn detail(self) -> bool {
        matches!(self, Self::Album(true))
    }
}
enum Anchor {
    Album(AlbumSource),
    Recording(ratings::RecordingSelection),
}
macro_rules! editor {
    ($s:expr,$lane:expr) => {
        match $lane {
            TagSurface::Album(detail) => &mut $s.album_rating.tags[detail as usize],
            TagSurface::Recording => &mut $s.recording_personal.tags,
        }
    };
}
#[derive(Debug, Clone)]
pub enum TagEvent {
    Observed {
        detail: TagSurface,
        epoch: u64,
        result: Result<db::Token, String>,
    },
    Read {
        detail: TagSurface,
        epoch: u64,
        written: bool,
        album_changed: bool,
        result: Result<db::Snapshot, String>,
    },
    Played {
        detail: TagSurface,
        epoch: u64,
        result: Result<(), String>,
    },
}
impl TagEvent {
    pub(in crate::app_controller) fn detail(&self) -> bool {
        match self {
            Self::Observed { detail, .. }
            | Self::Read { detail, .. }
            | Self::Played { detail, .. } => detail.detail(),
        }
    }
}
impl TwilightDesktopApp {
    fn publish_tag_surface(&mut self, lane: TagSurface, cx: &mut Context<Self>) {
        if lane == TagSurface::Recording {
            let view = self.recording_personal.tags.view.clone();
            self.dialogs_host.update(cx, |h, cx| {
                if h.model.active_dialog == Some(DialogKind::TrackInfo) {
                    h.model.track_info.personal_tags = view;
                    cx.notify();
                }
            });
        } else {
            self.publish_rating(cx);
        }
    }
    pub(in crate::app_controller) fn observe_release_tags(&mut self, cx: &mut Context<Self>) {
        self.sync_recording_personal(cx);
        if self.recording_personal.scope.is_some() {
            self.check_tag_view(TagSurface::Recording, cx);
        }
        let detail =
            self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::AlbumMetadata);
        self.rating_lane(detail, |s| s.check_tag_view(TagSurface::Album(detail), cx));
    }
    fn check_tag_view(&mut self, detail: TagSurface, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let e = editor!(self, detail);
        let Some(v) = &e.view else { return };
        if !v.ready()
            || v.playing
            || e.probe.is_some()
            || v.retained.is_some()
            || v.rename_id.is_some()
            || v.delete.is_some()
            || !v.create_name.is_empty()
        {
            return;
        }
        let epoch = e.epoch;
        e.probe = Some(epoch);
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || db::current_token(rt.app().db()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &events,
                AppEvent::AlbumTags(Box::new(TagEvent::Observed {
                    detail,
                    epoch,
                    result,
                })),
            );
        })
        .detach();
    }
    pub(super) fn sync_release_tags(&mut self, cx: &mut Context<Self>) {
        self.bind_tag_view(self.is_inspector(), cx);
    }
    fn bind_tag_view(&mut self, detail: bool, cx: &mut Context<Self>) {
        let id = self
            .album_rating
            .model
            .as_ref()
            .and_then(|m| m.selected_id.clone());
        self.bind_personal_tags(TagSurface::Album(detail), id, cx);
    }
    pub(in crate::app_controller) fn bind_personal_tags(
        &mut self,
        detail: TagSurface,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let e = editor!(self, detail);
        if e.view.as_ref().map(|v| &v.entity_id) == id.as_ref() {
            return;
        }
        e.clear();
        if let Some(id) = id {
            e.view = Some(Model {
                detail: detail.detail(),
                entity_id: id,
                ..Default::default()
            });
            self.read_release_tags(detail, true, None, cx);
        }
    }
    fn read_release_tags(
        &mut self,
        detail: TagSurface,
        fresh: bool,
        write: Option<(String, db::Mutation)>,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(source) = (match detail {
            TagSurface::Album(_) => self.album_rating.source.clone().map(Anchor::Album),
            TagSurface::Recording => self.recording_personal.scope.clone().map(Anchor::Recording),
        }) else {
            return;
        };
        let e = editor!(self, detail);
        e.cancel();
        let epoch = e.advance();
        let Some(v) = &mut e.view else { return };
        let entity = v.entity_id.clone();
        let observed = v.snapshot.as_ref().map(|s| s.token);
        let expected = if fresh { None } else { observed };
        v.loading = true;
        v.error = None;
        v.notice = None;
        e.query.retained = v.retained.as_ref().and_then(|d| d.id().map(str::to_owned));
        let mut q = e.query.clone();
        self.publish_tag_surface(detail, cx);
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let task = tokio::task::spawn_blocking(move || {
                let db = rt.app().db();
                let mut written = false;
                let result: DbResult<db::Snapshot> = (|| {
                    if let Some((target, edit)) = write {
                        match &source {
                            Anchor::Album(source) => {
                                if let Some(b) = &source.release {
                                    b.target()?;
                                }
                                db::apply_for_view(db, &target, &edit, observed)?;
                            }
                            Anchor::Recording(scope) => {
                                db::apply_for_recording(db, scope, &target, &edit, observed)?;
                            }
                        }
                        written = true;
                        q.retained = None;
                        if let db::Mutation::Delete { id, .. } = edit
                            && q.selected.as_ref() == Some(&id)
                        {
                            q.selected = None;
                        }
                    }
                    let fence = if written { None } else { expected.as_ref() };
                    let snapshot = |q: &db::Query, fence: Option<&db::Token>| {
                        let source = match &source {
                            Anchor::Recording(r) => {
                                return db::snapshot_for_recording(db, r, q, fence);
                            }
                            Anchor::Album(a) => a,
                        };
                        if let Some(b) = &source.release {
                            b.target()?;
                            let v = db::snapshot(db, &entity, q, fence)?;
                            b.browser.check(&b.scope.token)?;
                            return Ok(v);
                        }
                        db::snapshot_for_album(
                            db,
                            &entity,
                            q,
                            fence,
                            &source.item.members,
                            source.library,
                        )
                    };
                    let mut snap = match snapshot(&q, fence) {
                        Err(DbError::NotFound(_)) if (fresh || written) && q.selected.is_some() => {
                            q.selected = None;
                            snapshot(&q, fence)?
                        }
                        other => other?,
                    };
                    // After removing the last item on a page return to a valid page.
                    let mut adjusted = false;
                    for (offset, total) in [
                        (&mut q.assigned, Some(snap.assigned.total)),
                        (
                            &mut q.members,
                            snap.selected.as_ref().map(|d| d.members.total),
                        ),
                        (
                            &mut q.recordings,
                            snap.selected.as_ref().map(|d| d.recordings.total),
                        ),
                    ] {
                        if total.is_some_and(|t| *offset > 0 && *offset >= t) {
                            *offset = 0;
                            adjusted = true;
                        }
                    }
                    if q.list
                        .is_some_and(|o| o > 0 && snap.list.as_ref().is_some_and(|p| o >= p.total))
                    {
                        q.list = Some(0);
                        adjusted = true;
                    }
                    if adjusted {
                        snap = snapshot(&q, Some(&snap.token))?;
                    }
                    Ok(snap)
                })();
                (
                    written,
                    matches!(result, Err(DbError::AlbumReleaseChanged)),
                    result.map_err(|e| e.to_string()),
                )
            })
            .await;
            let (written, album_changed, result) =
                task.unwrap_or_else(|e| (false, false, Err(e.to_string())));
            push_event(
                &events,
                AppEvent::AlbumTags(Box::new(TagEvent::Read {
                    detail,
                    epoch,
                    written,
                    album_changed,
                    result,
                })),
            );
        })
        .detach();
    }
    pub(in crate::app_controller) fn handle_release_tags(
        &mut self,
        detail: TagSurface,
        id: &str,
        generation: u64,
        intent: Intent,
        cx: &mut Context<Self>,
    ) {
        let e = editor!(self, detail);
        let Some(v) = &mut e.view else { return };
        if v.entity_id != id || v.generation != generation || v.loading {
            return;
        }
        let ready = v.ready();
        match intent {
            Intent::CancelPlay => {
                e.cancel();
                e.advance();
                self.publish_tag_surface(detail, cx);
                return;
            }
            Intent::Play(start) if ready && !v.playing => {
                let Some(s) = &v.snapshot else { return };
                let Some(d) = &s.selected else { return };
                if d.recordings.total == 0
                    || start
                        .as_ref()
                        .is_some_and(|id| !d.recordings.items.iter().any(|r| &r.source_id == id))
                {
                    return;
                }
                let tag = d.tag.id.clone();
                let token = s.token;
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let cancel = Arc::new(AtomicBool::new(false));
                e.play = Some(cancel.clone());
                v.playing = true;
                v.error = None;
                v.notice = None;
                let epoch = e.advance();
                let events = self.event_queue.clone();
                let seen = rt.app().playback().try_snapshot();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let expected = clicked_playback(&rt, seen).await;
                    let result = rt
                        .play_tag_collection(expected, tag, token, start, cancel)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::AlbumTags(Box::new(TagEvent::Played {
                            detail,
                            epoch,
                            result,
                        })),
                    );
                })
                .detach();
            }
            Intent::Toggle => {
                v.opened = !v.opened;
                e.query.list = v.opened.then_some(0);
                let fresh = v.blocked;
                self.read_release_tags(detail, fresh, None, cx);
                return;
            }
            Intent::Refresh => {
                if e.album_changed && matches!(detail, TagSurface::Album(_)) {
                    if !detail.detail() {
                        self.refresh_search_library_detail(cx);
                    }
                    if self
                        .album_rating
                        .model
                        .as_ref()
                        .is_some_and(|m| !m.busy && m.draft.is_none())
                    {
                        self.run_rating(self.rating_query(), None, cx);
                    }
                }
                self.read_release_tags(detail, true, None, cx);
                return;
            }
            Intent::Select(selected) if ready || selected.is_none() => {
                if selected.as_ref().is_some_and(|id| v.find_tag(id).is_none()) {
                    return;
                }
                e.query.selected = selected;
                e.query.members = 0;
                e.query.recordings = 0;
                v.rename_id = None;
                v.delete = None;
                self.read_release_tags(detail, false, None, cx);
                return;
            }
            Intent::Page(k, offset) if ready => {
                match k {
                    TagPageKind::Assigned => e.query.assigned = offset,
                    TagPageKind::List => e.query.list = Some(offset),
                    TagPageKind::Members => e.query.members = offset,
                    TagPageKind::Recordings => e.query.recordings = offset,
                };
                self.read_release_tags(detail, false, None, cx);
                return;
            }
            Intent::CreateName(name) if ready => v.create_name = name,
            Intent::RenameName(name) if ready => v.rename_name = name,
            Intent::BeginRename(tag) if ready => {
                v.rename_name = tag
                    .as_ref()
                    .and_then(|id| v.find_tag(id))
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                v.rename_id = tag;
                v.delete = None;
            }
            Intent::ConfirmDelete(tag) if ready => {
                v.delete = tag.as_ref().and_then(|id| v.find_tag(id)).cloned();
                v.rename_id = None;
            }
            Intent::Discard => {
                v.retained = None;
                e.query.retained = None;
            }
            intent @ (Intent::Edit(_) | Intent::Retry) if ready => {
                let draft = if let Intent::Edit(d) = intent {
                    if let TagEdit::Delete { id, .. } = &d
                        && !v.delete.as_ref().is_some_and(|t| &t.id == id)
                    {
                        return;
                    }
                    if let TagEdit::Member {
                        entity, present, ..
                    } = &d
                        && entity != id
                        && (*present
                            || !v
                                .snapshot
                                .as_ref()
                                .and_then(|s| s.selected.as_ref())
                                .is_some_and(|d| d.members.items.iter().any(|m| &m.id == entity)))
                    {
                        return;
                    }
                    d
                } else {
                    let Some(d) = v.retained.clone() else { return };
                    d
                };
                let Some(mutation) = v.materialize(&draft) else {
                    return;
                };
                v.retained = Some(draft);
                v.delete = None;
                self.read_release_tags(detail, true, Some(mutation), cx);
                return;
            }
            _ => return,
        }
        self.publish_tag_surface(detail, cx);
    }
    pub(in crate::app_controller) fn finish_release_tags(
        &mut self,
        event: TagEvent,
        cx: &mut Context<Self>,
    ) {
        let detail = match &event {
            TagEvent::Observed { detail, .. }
            | TagEvent::Read { detail, .. }
            | TagEvent::Played { detail, .. } => *detail,
        };
        let e = editor!(self, detail);
        let Some(v) = &mut e.view else { return };
        match event {
            TagEvent::Observed {
                detail,
                epoch,
                result,
            } => {
                if e.probe == Some(epoch) {
                    e.probe = None;
                }
                if epoch != e.epoch
                    || !v.ready()
                    || v.playing
                    || v.retained.is_some()
                    || v.rename_id.is_some()
                    || v.delete.is_some()
                    || !v.create_name.is_empty()
                {
                    return;
                }
                match result {
                    Ok(token) if v.snapshot.as_ref().is_some_and(|s| s.token != token) => {
                        self.read_release_tags(detail, true, None, cx);
                        return;
                    }
                    Err(error) => {
                        v.blocked = true;
                        v.error = Some(format!("标签读取失败：{error}"));
                    }
                    _ => return,
                }
            }
            TagEvent::Played { epoch, result, .. } if e.epoch == epoch => {
                e.play = None;
                v.playing = false;
                match result {
                    Ok(()) => v.notice = Some("已开始播放标签集合".into()),
                    Err(msg) => v.error = Some(msg),
                }
            }
            TagEvent::Read {
                epoch,
                written,
                album_changed,
                result,
                ..
            } if e.epoch == epoch => {
                e.album_changed = album_changed;
                v.loading = false;
                if written {
                    if matches!(&v.retained, Some(TagEdit::Create(_))) {
                        v.create_name.clear();
                    }
                    v.retained = None;
                    v.rename_id = None;
                    v.rename_name.clear();
                    e.query.retained = None;
                    v.notice = Some("标签已保存".into());
                }
                match result {
                    Ok(s) => {
                        v.blocked = false;
                        e.query.assigned = s.assigned.offset;
                        e.query.list = s.list.as_ref().map(|p| p.offset);
                        e.query.selected = s.selected.as_ref().map(|d| d.tag.id.clone());
                        e.query.members = s.selected.as_ref().map_or(0, |d| d.members.offset);
                        e.query.recordings = s.selected.as_ref().map_or(0, |d| d.recordings.offset);
                        v.snapshot = Some(s);
                    }
                    Err(message) => {
                        v.blocked = true;
                        v.error = Some(if v.retained.is_some() {
                            format!("标签操作未完成：{message}。请重新读取标签并核对保留的操作。")
                        } else {
                            format!("标签读取失败：{message}")
                        });
                    }
                }
            }
            _ => return,
        }
        self.publish_tag_surface(detail, cx);
    }
}
