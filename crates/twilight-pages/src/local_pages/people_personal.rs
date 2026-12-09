//! Personal data belongs to the selected entity, not the search text or its first recording.
use crate::album_rating::{
    self, AlbumPreferenceIntent as PrefIntent, AlbumPreferenceModel, AlbumRatingIntent,
    AlbumTagsModel, TagEdit, TagIntent, TagPageKind,
};
use gpui::{prelude::*, *};
use twilight_ui::{ActiveLocaleState, l};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use twilight_core::{
    TwilightRuntime,
    twilight_db::{
        DbError, PreferenceState,
        music_preferences::{PreferenceToken, exploration as preferences},
        music_tags as tags,
    },
};

pub struct Section {
    rt: Arc<TwilightRuntime>,
    id: String,
    kind: String,
    preference: AlbumPreferenceModel,
    token: Option<PreferenceToken>,
    tags: AlbumTagsModel,
    query: tags::Query,
    play: Option<Arc<AtomicBool>>,
}
impl Drop for Section {
    fn drop(&mut self) {
        self.cancel_play();
    }
}
impl Section {
    /// Detached album departure: retain presentation without polling or playback ownership.
    pub(super) fn detached(&self) -> Self {
        Self { rt:self.rt.clone(), id:self.id.clone(), kind:self.kind.clone(),
            preference:self.preference.clone(), token:self.token.clone(), tags:self.tags.clone(),
            query:self.query.clone(), play:None }
    }
    pub fn new(rt: Arc<TwilightRuntime>, id: String, kind: String, cx: &mut Context<Self>) -> Self {
        let mut s = Self {
            rt,
            kind,
            preference: AlbumPreferenceModel {
                entity_id: id.clone(),
                ..Default::default()
            },
            token: None,
            tags: AlbumTagsModel {
                entity_id: id.clone(),
                ..Default::default()
            },
            id,
            query: Default::default(),
            play: None,
        };
        s.pref(PrefIntent::Refresh, cx);
        s.read_tags(true, None, cx);
        s.watch(cx);
        s
    }
    fn cancel_play(&mut self) {
        if let Some(flag) = self.play.take() {
            flag.store(true, Ordering::Release);
        }
        self.tags.playing = false;
    }
    fn watch(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1250))
                    .await;
                let Ok((rt, id, kind, pg, tg, p, t)) = weak.update(cx, |s, _| {
                    (
                        s.rt.clone(),
                        s.id.clone(),
                        s.kind.clone(),
                        s.preference.generation,
                        s.tags.generation,
                        s.token.clone().filter(|_| {
                            s.preference.ready
                                && !s.preference.saving
                                && !s.preference.loading
                                && !s.preference.blocked
                        }),
                        s.tags
                            .snapshot
                            .as_ref()
                            .filter(|_| s.tags.ready() && !s.tags.playing)
                            .map(|x| x.token),
                    )
                }) else {
                    break;
                };
                if p.is_none() && t.is_none() {
                    continue;
                }
                let (fresh_p, fresh_t) = cx
                    .background_executor()
                    .spawn(async move {
                        let db = rt.app().db();
                        (
                            p.as_ref()
                                .map(|_| preferences::detail(db, &id, &kind).map(|d| d.token)),
                            t.map(|_| tags::current_token(db)),
                        )
                    })
                    .await;
                if weak
                    .update(cx, |s, cx| {
                        let mut changed = false;
                        if s.preference.generation == pg
                            && let Some(r) = fresh_p
                            && r.ok() != s.token
                        {
                            s.preference.ready = false;
                            s.preference.blocked = true;
                            changed = true;
                        }
                        if s.tags.generation == tg
                            && let Some(r) = fresh_t
                            && r.ok() != t
                        {
                            s.tags.blocked = true;
                            s.tags.snapshot = None;
                            s.tags.notice = None;
                            changed = true;
                        }
                        if changed {
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    fn pref(&mut self, intent: PrefIntent, cx: &mut Context<Self>) {
        let v = &mut self.preference;
        if v.saving || v.loading {
            return;
        }
        if intent == PrefIntent::DiscardDraft {
            v.draft = None;
            cx.notify();
            return;
        }
        let state = match intent {
            PrefIntent::Set(s) => Some(s),
            PrefIntent::SaveDraft => v.draft,
            _ => None,
        };
        if state.is_some()
            && (!v.ready || v.blocked || state == Some(v.saved.unwrap_or(PreferenceState::None)))
        {
            return;
        }
        if let Some(s) = state {
            v.draft = Some(s)
        }
        v.loading = state.is_none();
        v.saving = state.is_some();
        v.error = None;
        v.notice = None;
        v.generation += 1;
        let generation = v.generation;
        let locale = ActiveLocaleState::current(cx);
        let (rt, id, kind, receipt) = (
            self.rt.clone(),
            self.id.clone(),
            self.kind.clone(),
            self.token.clone(),
        );
        cx.spawn(async move |weak, cx| {
            let intended_target = receipt.as_ref().map(|r| r.target_key.clone());
            let read = cx
                .background_executor()
                .spawn(async move {
                    let db = rt.app().db();
                    if let Some(value) = state {
                        let token = receipt.ok_or_else(|| {
                            DbError::invalid_arg(l(
                                locale,
                                "请先读取偏好",
                                "Please load preferences first",
                            ))
                        })?;
                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as i64;
                        preferences::set(db, &id, &kind, &token, value, now)?;
                    }
                    preferences::detail(db, &id, &kind)
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                let v = &mut s.preference;
                if v.generation != generation {
                    return;
                }
                v.loading = false;
                v.saving = false;
                match read {
                    Ok(d) => {
                        v.ready = true;
                        v.blocked = false;
                        v.shared_identity = d.scope == "identity";
                        v.organization_only =
                            d.kind == "work" || (d.kind == "artist" && !v.shared_identity);
                        v.saved = d.value.map(|v| v.state);
                        let same_target = intended_target.as_ref() == Some(&d.token.target_key);
                        s.token = Some(d.token);
                        if (state.is_none() || same_target)
                            && v.draft == Some(v.saved.unwrap_or(PreferenceState::None))
                        {
                            v.draft = None;
                        }
                        if state.is_some() && (!same_target || v.saved != state) {
                            v.notice = Some(
                                l(
                                    locale,
                                    "已读取当前状态；偏好或身份已变化，请核对后再操作。",
                                    "Loaded latest state; preference or identity changed—please verify before editing.",
                                )
                                .into(),
                            );
                        } else if state.is_some() && v.draft.is_none() {
                            v.notice = Some(l(locale, "偏好已保存", "Preference saved").into())
                        }
                    }
                    Err(e) => {
                        v.ready = false;
                        v.blocked = true;
                        s.token = None;
                        v.error = Some(
                            if matches!(e, DbError::StaleRevision { .. }) && state.is_some() {
                                l(
                                    locale,
                                    "偏好或身份已变化，操作已保留，请重新读取核对。",
                                    "Preference or identity changed; your action is kept—reload to verify.",
                                )
                                .into()
                            } else if locale.is_en() {
                                format!("{e}. Reload preferences before deciding whether to save.")
                            } else {
                                format!("{e}。请重新读取偏好后再决定是否保存。")
                            },
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn read_tags(
        &mut self,
        fresh: bool,
        write: Option<(String, tags::Mutation)>,
        cx: &mut Context<Self>,
    ) {
        self.cancel_play();
        let v = &mut self.tags;
        v.generation += 1;
        let generation = v.generation;
        v.loading = true;
        v.error = None;
        v.notice = None;
        let (rt, id, seen) = (
            self.rt.clone(),
            self.id.clone(),
            v.snapshot.as_ref().map(|s| s.token),
        );
        let locale = ActiveLocaleState::current(cx);
        self.query.retained = v.retained.as_ref().and_then(|d| d.id().map(str::to_owned));
        let mut q = self.query.clone();
        cx.spawn(async move |weak, cx| {
            let (written, result) = cx
                .background_executor()
                .spawn(async move {
                    let mut written = false;
                    let db = rt.app().db();
                    let result = (|| {
                        if let Some((target, edit)) = write {
                            tags::apply_for_view(db, &target, &edit, seen)?;
                            written = true;
                            q.retained = None;
                            q.assigned = 0;
                            q.list = q.list.map(|_| 0);
                            q.members = 0;
                            q.recordings = 0;
                            if let tags::Mutation::Delete { id, .. } = &edit
                                && q.selected.as_ref() == Some(id)
                            {
                                q.selected = None;
                            }
                        }
                        let fence = if fresh || written {
                            None
                        } else {
                            seen.as_ref()
                        };
                        let mut snapshot = match tags::snapshot(db, &id, &q, fence) {
                            Err(DbError::NotFound(_))
                                if (fresh || written) && q.selected.is_some() =>
                            {
                                q.selected = None;
                                tags::snapshot(db, &id, &q, fence)?
                            }
                            r => r?,
                        };
                        let mut adjusted = false;
                        for (offset, total) in [
                            (&mut q.assigned, Some(snapshot.assigned.total)),
                            (
                                &mut q.members,
                                snapshot.selected.as_ref().map(|d| d.members.total),
                            ),
                            (
                                &mut q.recordings,
                                snapshot.selected.as_ref().map(|d| d.recordings.total),
                            ),
                        ] {
                            if *offset > 0 && total.is_some_and(|n| *offset >= n) {
                                *offset = 0;
                                adjusted = true
                            }
                        }
                        if let (Some(offset), Some(page)) = (q.list, &snapshot.list)
                            && offset > 0
                            && offset >= page.total
                        {
                            q.list = Some(0);
                            adjusted = true;
                        }
                        if adjusted {
                            snapshot = tags::snapshot(db, &id, &q, Some(&snapshot.token))?
                        }
                        Ok::<_, DbError>((snapshot, q))
                    })();
                    (written, result)
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                let v = &mut s.tags;
                if v.generation != generation {
                    return;
                }
                v.loading = false;
                if written {
                    if matches!(v.retained, Some(TagEdit::Create(_))) {
                        v.create_name.clear();
                    }
                    v.retained = None;
                    v.rename_id = None;
                    v.rename_name.clear();
                    v.delete = None;
                }
                match result {
                    Ok((snap, q)) => {
                        v.blocked = false;
                        v.snapshot = Some(snap);
                        s.query = q;
                        if written {
                            v.notice = Some(l(locale, "标签已保存", "Tags saved").into())
                        }
                    }
                    Err(e) => {
                        v.blocked = true;
                        v.snapshot = None;
                        v.error = Some(if written {
                            if locale.is_en() {
                                format!("Tags written, reload failed: {e}")
                            } else {
                                format!("已写入标签，重新读取失败：{e}")
                            }
                        } else if v.retained.is_some() {
                            if locale.is_en() {
                                format!(
                                    "Tag operation incomplete: {e}. Reload tags and check kept edits."
                                )
                            } else {
                                format!("标签操作未完成：{e}。请重新读取标签并核对保留的操作。")
                            }
                        } else if locale.is_en() {
                            format!("Failed to load tags: {e}")
                        } else {
                            format!("标签读取失败：{e}")
                        })
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn tag_intent(&mut self, intent: TagIntent, cx: &mut Context<Self>) {
        use TagIntent as I;
        if self.tags.loading {
            return;
        }
        let ready = self.tags.ready();
        let v = &mut self.tags;
        match intent {
            I::CancelPlay => {
                self.cancel_play();
                self.tags.generation += 1;
            }
            I::Toggle => {
                v.opened = !v.opened;
                self.query.list = v.opened.then_some(0);
                let fresh = v.blocked;
                self.read_tags(fresh, None, cx);
                return;
            }
            I::Refresh => {
                self.read_tags(true, None, cx);
                return;
            }
            I::Discard => {
                v.retained = None;
                self.query.retained = None;
            }
            _ if !ready => return,
            I::CreateName(name) => v.create_name = name,
            I::RenameName(name) => v.rename_name = name,
            I::BeginRename(id) => {
                v.rename_name = id
                    .as_ref()
                    .and_then(|id| v.find_tag(id))
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                v.rename_id = id;
                v.delete = None;
            }
            I::ConfirmDelete(id) => {
                v.delete = id.as_ref().and_then(|id| v.find_tag(id)).cloned();
                v.rename_id = None;
            }
            I::Select(id) => {
                if id.as_ref().is_some_and(|id| v.find_tag(id).is_none()) {
                    return;
                }
                v.rename_id = None;
                v.delete = None;
                self.query.selected = id;
                self.query.members = 0;
                self.query.recordings = 0;
                self.read_tags(false, None, cx);
                return;
            }
            I::Page(k, n) => {
                match k {
                    TagPageKind::Assigned => self.query.assigned = n,
                    TagPageKind::List => self.query.list = Some(n),
                    TagPageKind::Members => self.query.members = n,
                    TagPageKind::Recordings => self.query.recordings = n,
                }
                self.read_tags(false, None, cx);
                return;
            }
            action @ (I::Edit(_) | I::Retry) => {
                let (draft, retry) = match action {
                    I::Edit(d) => (d, false),
                    I::Retry => {
                        let Some(d) = v.retained.clone() else { return };
                        (d, true)
                    }
                    _ => unreachable!(),
                };
                if let TagEdit::Delete { id, .. } = &draft
                    && !retry
                    && v.delete.as_ref().map(|t| &t.id) != Some(id)
                {
                    return;
                }
                if let TagEdit::Member {
                    entity, present, ..
                } = &draft
                    && entity != &self.id
                    && (*present
                        || !v
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.selected.as_ref())
                            .is_some_and(|d| d.members.items.iter().any(|m| &m.id == entity)))
                {
                    return;
                }
                let Some(write) = v.materialize(&draft) else {
                    return;
                };
                v.retained = Some(draft);
                v.delete = None;
                self.read_tags(false, Some(write), cx);
                return;
            }
            I::Play(start) => {
                if v.playing {
                    return;
                }
                let Some(snap) = &v.snapshot else { return };
                let Some(tag) = &snap.selected else { return };
                if tag.recordings.total == 0
                    || start
                        .as_ref()
                        .is_some_and(|id| !tag.recordings.items.iter().any(|r| &r.source_id == id))
                {
                    return;
                }
                let (rt, id, token) = (self.rt.clone(), tag.tag.id.clone(), snap.token);
                let expected = rt.app().playback().snapshot();
                let cancel = Arc::new(AtomicBool::new(false));
                self.play = Some(cancel.clone());
                v.playing = true;
                v.generation += 1;
                v.error = None;
                v.notice = None;
                let locale = ActiveLocaleState::current(cx);
                let g = v.generation;
                cx.spawn(async move |weak, cx| {
                    let result = gpui_tokio::Tokio::spawn(cx, async move {
                        rt.play_tag_collection(expected, id, token, start, cancel)
                            .await
                    })
                    .await;
                    let _ = weak.update(cx, |s, cx| {
                        if s.tags.generation == g {
                            s.tags.playing = false;
                            s.play = None;
                            match result {
                                Ok(Ok(_)) => {
                                    s.tags.notice = Some(
                                        l(locale, "已开始播放标签集合", "Playing tag collection")
                                            .into(),
                                    )
                                }
                                Ok(Err(e)) => s.tags.error = Some(e.to_string()),
                                Err(e) => s.tags.error = Some(e.to_string()),
                            }
                            cx.notify()
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
}
impl Render for Section {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let acx = cx.to_async();
        let send = Rc::new(move |intent| {
            let weak = weak.clone();
            acx.spawn(async move |cx| {
                let _ = weak.update(cx, |s, cx| match intent {
                    AlbumRatingIntent::Tags {
                        generation, intent, ..
                    } if generation == s.tags.generation => s.tag_intent(intent, cx),
                    AlbumRatingIntent::Preference { generation, intent }
                        if generation == s.preference.generation =>
                    {
                        s.pref(intent, cx)
                    }
                    _ => (),
                });
            })
            .detach()
        });
        album_rating::exploration_personal(
            if self.kind == "work" {
                "作品"
            } else {
                "人物"
            },
            &self.preference,
            &self.tags,
            send,
            w,
            cx,
        )
    }
}
