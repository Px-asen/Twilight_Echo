use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_core::{
    hub::ReleasePlayback,
    twilight_db::{
        album_browse::{Scope, Token},
        music_identity as identity, music_ratings as ratings,
    },
};
use twilight_pages::album_rating::AlbumPreview;
use twilight_pages::album_rating::{ReleaseIntent as I, ReleaseModel as M, ReleaseTab as Tab};
fn metadata_language(rt: &TwilightRuntime) -> String {
    rt.app()
        .settings()
        .snapshot()
        .music_identification
        .language
        .unwrap_or_else(|| {
            if rt.app().resolved_locale().tag() == "en-US" {
                "en".into()
            } else {
                "zh-Hans".into()
            }
        })
}
#[derive(Default)]
pub(super) struct PreviewState {
    key: Option<(String, String)>,
    requested: Option<String>,
    base_release: Option<String>,
    base_offset: usize,
    pub(super) project: bool,
    failed: bool,
    offset: usize,
    job: u64,
    pending: bool,
    token: Option<Token>,
}
impl PreviewState {
    pub(super) fn leave_album(&mut self) {
        *self = Self {
            job: self.job + 1,
            ..Default::default()
        };
    }
}
#[derive(Default)]
pub(super) struct State {
    pub(super) model: M,
    album: String,
    pub(super) job: u64,
    probe: Option<u64>,
    artwork_read: u64,
    cancel: Option<Arc<AtomicBool>>,
}
impl State {
    pub(super) fn editor_ready(&self) -> bool {
        !self.model.busy
            && !self.model.blocked
            && self
                .model
                .sources
                .as_ref()
                .and_then(|s| s.release.as_ref())
                .is_some()
    }
    pub(super) fn advance(&mut self) -> u64 {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Release)
        }
        self.probe = None;
        self.job += 1;
        self.model.generation = self.job;
        self.job
    }
    pub(super) fn clear(&mut self) {
        self.advance();
        *self = Self {
            job: self.job,
            artwork_read: self.artwork_read + 1,
            ..Default::default()
        }
    }
}
#[derive(Debug, Clone)]
pub enum Event {
    Preview(u64, Result<Option<Box<(Token, AlbumPreview)>>, String>),
    Read(u64, Result<Box<M>, String>),
    IdentityPreview(u64, Result<Box<identity::review::Preview>, String>),
    IdentityWritten(u64, Result<String, String>),
    Requested(u64, bool, Result<(String, String), String>),
    MetadataWritten(u64, bool, Result<(), String>),
    ArtworkPicked(
        u64,
        String,
        Result<Option<twilight_core::twilight_db::personal_artwork::Bitmap>, String>,
    ),
    Played(u64, bool, Result<ReleasePlayback, String>),
    Check(u64, Result<Option<(i64, serde_json::Value)>, String>),
}
#[derive(Default, Clone)]
struct Query {
    subject: Option<String>,
    subject_offset: usize,
    offset: usize,
    release: Option<String>,
    source_offset: usize,
    token: Option<Token>,
    review: Option<String>,
    history: Option<usize>,
}
impl TwilightDesktopApp {
    fn publish_release(&mut self, cx: &mut Context<Self>) {
        let m = &self.release.model;
        self.dialogs_host.update(cx, |h, cx| {
            h.model.release_browser = m.clone();
            cx.notify()
        });
    }
    pub(super) fn open_release_panel(
        &mut self,
        album: String,
        tab: Tab,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        self.release.clear();
        self.observe_album_preview(cx);
        let page = &self.local_pages.read(cx).model;
        let Some(a) = &page.selected_album else {
            return;
        };
        let facts = page.album_detail_facts.as_ref();
        let duration_label =
            facts.and_then(|f| twilight_pages::album_rating::duration_label(f.duration_sec));
        let duration = duration_label.as_ref().map_or_else(
            || format!("{} 首", a.track_count),
            |d| format!("{d} · {} 首", a.track_count),
        );
        let album_type = if (1..=3).contains(&a.track_count) {
            "单曲 / EP"
        } else {
            "专辑"
        };
        let date = a
            .release_date
            .as_deref()
            .or_else(|| {
                page.album_metadata
                    .as_ref()
                    .filter(|p| p.current(page.album_rating.as_ref()))
                    .and_then(|p| p.date.as_ref())
                    .map(|f| f.value.as_str())
            })
            .and_then(twilight_core::twilight_db::album_browse::metadata::date_label);
        let format = facts
            .map(|f| {
                f.quality_label
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| f.formats.join(" / "))
            })
            .unwrap_or_default();
        self.release.album = album;
        self.release.model = M {
            tab,
            project_layer: self.album_preview.project,
            parent: self.album_preview.base_release.clone().unwrap_or_default(),
            release_offset: self.album_preview.base_offset,
            order: "default".into(),
            summary: twilight_pages::album_rating::concise_album(
                a,
                album_type,
                date.as_deref(),
                duration_label.as_deref(),
            ),
            album_type: album_type.into(),
            editor: twilight_pages::album_rating::MetadataEditor {
                expanded,
                ..Default::default()
            },
            duration,
            format,
            ..Default::default()
        };
        self.read_release(
            Query {
                subject: self.album_preview.requested.clone(),
                subject_offset: self.album_preview.offset,
                ..Default::default()
            },
            cx,
        );
    }
    fn release_query(&self, fresh: bool) -> Query {
        let m = &self.release.model;
        Query {
            subject: (!m.scope_entity.is_empty()).then(|| m.scope_entity.clone()),
            subject_offset: m.subjects.offset,
            offset: m.page.as_ref().map_or(0, |p| p.offset),
            release: m
                .sources
                .as_ref()
                .and_then(|p| p.release.as_ref().map(|r| r.id.clone())),
            source_offset: m.sources.as_ref().map_or(0, |p| p.offset),
            token: if fresh { None } else { m.subject_token.clone() },
            review: m
                .review_title
                .as_ref()
                .and_then(|_| m.identity.as_ref().map(|i| i.entity_id.clone())),
            history: m.history.as_ref().map(|h| h.offset),
        }
    }
    fn read_release(&mut self, q: Query, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let job = self.release.advance();
        let m = &mut self.release.model;
        m.busy = true;
        m.identity_editor.close_comparison();
        m.metadata = None;
        m.requested_metadata = None;
        m.playing = None;
        m.error.clear();
        m.blocked = false;
        m.order_open = false;
        m.result = None;
        m.notice.clear();
        let mut m = m.clone();
        let album = self.release.album.clone();
        let events = self.event_queue.clone();
        self.publish_release(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result: Result<Box<M>, String> = async {
                rt.sync_album_provider_contexts()
                    .await
                    .map_err(|e| e.to_string())?;
                let metadata_rt = rt.clone();
                let mut model = tokio::task::spawn_blocking(move || -> anyhow::Result<Box<M>> {
                    let db = rt.app().db();
                    let b = rt.app().album_browser();
                    let (lib, item) = rt.local_album_members(&album)?;
                    let rev = ratings::album_revisions(db)?;
                    if lib != rev.0 {
                        return Err(anyhow::anyhow!("曲库已变化，请重新读取"));
                    }
                    let (receipt, subjects) = b.subjects(
                        &item.members,
                        m.project_layer,
                        q.subject_offset,
                        q.token.as_ref(),
                    )?;
                    if receipt.content_revision != lib || receipt.catalog_revision != rev.1 {
                        return Err(anyhow::anyhow!("专辑成员已变化，请重新读取"));
                    }
                    let entity = subjects.select(q.subject.as_deref()).map(|s| s.id.clone());
                    m.subject_token = Some(receipt.clone());
                    m.subjects = subjects;
                    if !m.project_layer {
                        m.parent = entity.clone().unwrap_or_default();
                        m.release_offset = m.subjects.offset;
                    } else if !m.parent.is_empty() {
                        let (_, releases) =
                            b.subjects(&item.members, false, m.release_offset, Some(&receipt))?;
                        if !releases.items.iter().any(|r| r.id == m.parent) {
                            m.parent.clear();
                        }
                    }
                    let (page, sources) = if m.parent.is_empty() {
                        (None, None)
                    } else {
                        let mut page = b.browse(&m.parent, q.offset, 6, Some(&receipt))?;
                        if page.token.content_revision != rev.0
                            || page.token.catalog_revision != rev.1
                        {
                            return Err(anyhow::anyhow!("曲库或具体发行已变化，请重新读取"));
                        }
                        if q.offset > 0 && q.offset >= page.total {
                            page = b.browse(&m.parent, 0, 6, Some(&page.token))?
                        }
                        let chosen = q
                            .release
                            .as_deref()
                            .or_else(|| page.current_release.as_ref().map(|r| r.id.as_str()));
                        let mut sources = chosen
                            .map(|id| b.sources(&m.parent, id, q.source_offset, 20, &page.token))
                            .transpose()?;
                        if let Some(s) = &sources
                            && s.release.is_none()
                            && let Some(cur) = &page.current_release
                        {
                            sources = Some(b.sources(&m.parent, &cur.id, 0, 20, &page.token)?)
                        }
                        if let Some(s) = &sources
                            && s.offset > 0
                            && s.offset >= s.total
                            && let Some(r) = &s.release
                        {
                            sources = Some(b.sources(&m.parent, &r.id, 0, 20, &page.token)?)
                        }
                        (Some(page), sources)
                    };
                    if m.order == "streaming-first"
                        && sources
                            .as_ref()
                            .is_some_and(|s| s.provider_count > s.providers.len())
                    {
                        m.order = "default".into();
                        m.notice = "平台名单未完整列出，来源顺序已恢复默认。".into()
                    }
                    let review = q.review.as_ref().and_then(|id| {
                        sources
                            .as_ref()?
                            .items
                            .iter()
                            .filter_map(|i| i.playback_version.as_ref())
                            .find(|v| &v.entity_id == id)
                    });
                    m.review_title =
                        review.map(|v| format!("{} · 人工播放版本自身的资料关联", v.label));
                    let layer = entity
                        .as_ref()
                        .map(|id| identity::detail(db, id))
                        .transpose()?;
                    m.layer_state = layer
                        .as_ref()
                        .and_then(|d| d.link.as_ref())
                        .map_or_else(String::new, |l| l.state.clone());
                    m.identity = if let Some(v) = review {
                        Some(identity::detail(db, &v.entity_id)?)
                    } else {
                        layer
                    };
                    m.candidates = None;
                    m.history = None;
                    m.metadata = None;
                    m.artwork_mode = None;
                    if let Some(i) = &m.identity {
                        if m.tab == Tab::Curation || review.is_some() {
                            if m.identity_editor.entity != i.entity_id {
                                m.update_notice.clear();
                                m.update_error.clear();
                                m.identity_editor = Default::default();
                                m.identity_editor.entity = i.entity_id.clone();
                            }
                            m.identity_editor.personal_stamp =
                                Some(identity::review::personal_stamp(db)?);
                            m.candidates = Some(identity::candidates(
                                db,
                                &i.entity_id,
                                Some(m.identity_editor.filter()),
                                m.identity_editor.offset,
                                6,
                            )?);
                        }
                        m.history = q
                            .history
                            .map(|off| identity::history(db, &i.entity_id, off, 6))
                            .transpose()?;
                    }
                    if m.tab != Tab::Sources
                        && let Some(id) = &entity
                    {
                        if m.tab == Tab::Curation {
                            m.artwork_mode = b.artwork_mode(id, &receipt)?;
                        }
                        m.metadata = Some(b.metadata_view(
                            id,
                            id,
                            &metadata_language(&rt),
                            &receipt,
                            m.subjects.projects == 1 && !m.project_layer,
                        )?);
                    }
                    if m.tab == Tab::Curation {
                        m.task_revision = twilight_core::twilight_db::library::get_browse_revision(
                            db,
                            "metadataTasks",
                        )?;
                    }
                    b.check(&receipt)?;
                    m.scope_entity = entity.unwrap_or_default();
                    m.page = page;
                    m.sources = sources;
                    m.busy = false;
                    Ok(Box::new(m))
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
                if model.tab == Tab::Curation
                    && !model.scope_entity.is_empty()
                    && model.layer_state == "confirmed"
                {
                    model.requested_metadata = Some(
                        metadata_rt
                            .requested_metadata_view(
                                &model.scope_entity,
                                &metadata_language(&metadata_rt),
                            )
                            .await
                            .unwrap_or_else(|e| serde_json::json!({"error":e.to_string()})),
                    );
                }
                Ok(model)
            }
            .await;
            push_event(
                &events,
                AppEvent::Release(Box::new(Event::Read(job, result))),
            )
        })
        .detach();
    }
    pub(super) fn release_intent(&mut self, g: u64, i: I, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::AlbumMetadata)
            || g != self.release.model.generation
        {
            return;
        }
        let mut q = self.release_query(false);
        let m = &mut self.release.model;
        let ready = !m.busy && !m.blocked && m.playing.is_none();
        if m.editor.saving || m.source_editor.saving || m.identity_editor.saving {
            return;
        }
        match i {
            I::Subject(k) if ready && m.subjects.items.iter().any(|s| s.id == k) => {
                m.editor = Default::default();
                m.source_editor = Default::default();
                self.read_release(
                    Query {
                        subject: Some(k),
                        subject_offset: q.subject_offset,
                        token: q.token,
                        ..Default::default()
                    },
                    cx,
                );
                return;
            }
            I::SubjectPage(p) if ready && p < m.subjects.total => {
                m.editor = Default::default();
                m.source_editor = Default::default();
                self.read_release(
                    Query {
                        subject_offset: p,
                        token: q.token,
                        ..Default::default()
                    },
                    cx,
                );
                return;
            }
            I::Metadata(meta) => {
                self.release_metadata(meta, cx);
                return;
            }
            I::Tab(tab) => {
                if m.tab != tab && m.source_editor.reading {
                    self.release.artwork_read += 1;
                    m.source_editor.reading = false;
                }
                m.tab = tab;
                q.review = None;
                q.history = None;
                self.read_release(q, cx);
                return;
            }
            I::Layer(p) => {
                if m.project_layer != p {
                    m.editor = Default::default();
                    m.source_editor = Default::default();
                }
                m.project_layer = p;
                self.read_release(Query::default(), cx);
                return;
            }
            I::Refresh => {
                q.token = None;
                self.read_release(q, cx);
                return;
            }
            I::ReleasePage(off) if ready => {
                q.offset = off;
                self.read_release(q, cx);
                return;
            }
            I::Pick(k)
                if ready
                    && m.page
                        .as_ref()
                        .is_some_and(|p| p.items.iter().any(|r| r.id == k)) =>
            {
                q.release = Some(k);
                q.source_offset = 0;
                q.review = None;
                q.history = None;
                self.read_release(q, cx);
                return;
            }
            I::SourcePage(off) if ready => {
                q.source_offset = off;
                q.review = None;
                self.read_release(q, cx);
                return;
            }
            I::OrderMenu(v) if ready => m.order_open = v,
            I::Order(o)
                if ready
                    && (["default", "local-first"].contains(&o.as_str())
                        || o == "streaming-first"
                            && m.sources
                                .as_ref()
                                .is_some_and(|s| s.providers.len() == s.provider_count)) =>
            {
                m.order = o;
                m.order_open = false;
            }
            I::Attempts => m.attempts = !m.attempts,
            I::Identity(i) if ready => {
                self.identity_intent(i, cx);
                return;
            }
            I::History(h) if ready => {
                q.history = h;
                self.read_release(q, cx);
                return;
            }
            I::CloseReview if ready => {
                q.review = None;
                q.history = None;
                self.read_release(q, cx);
                return;
            }
            I::Review(id) if ready => {
                q.review = Some(id);
                q.history = None;
                self.read_release(q, cx);
                return;
            }
            I::Cancel => {
                self.release.advance();
                self.release.model.playing = None;
                self.release.model.notice = "已取消准备播放".into();
            }
            I::Play(id, unified) if ready => {
                let Some(s) = &m.sources else { return };
                let Some(r) = &s.release else { return };
                if !s.items.iter().any(|r| r.source_id == id) {
                    return;
                }
                let order = match m.order.as_str() {
                    "local-first" => vec!["local".into()],
                    "streaming-first" => s
                        .providers
                        .iter()
                        .filter(|p| p.as_str() != "local")
                        .cloned()
                        .collect(),
                    _ => vec![],
                };
                let scope = Scope {
                    entity_id: m.parent.clone(),
                    release_id: r.id.clone(),
                    token: s.token.clone(),
                };
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let seen = rt.app().playback().try_snapshot();
                m.result = None;
                m.attempts = false;
                m.error.clear();
                m.notice.clear();
                m.playing = Some(id.clone());
                let job = self.release.advance();
                let cancel = Arc::new(AtomicBool::new(false));
                self.release.cancel = Some(cancel.clone());
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let expect = clicked_playback(&rt, seen).await;
                    let res = rt
                        .play_release_source(expect, scope, id, unified, order, cancel)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::Release(Box::new(Event::Played(job, unified, res))),
                    );
                })
                .detach();
            }
            _ => return,
        }
        self.publish_release(cx);
    }
    pub(super) fn observe_release_panel(&mut self, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::AlbumMetadata)
            || self.release.probe.is_some()
        {
            return;
        }
        let m = &self.release.model;
        if m.busy || m.blocked || m.playing.is_some() || m.editor.saving || m.source_editor.saving {
            return;
        }
        let Some(t) = m.subject_token.clone() else {
            return;
        };
        let personal =
            if (m.tab == Tab::Curation || m.review_title.is_some()) && !m.identity_editor.invalid {
                m.identity_editor.personal_stamp
            } else {
                None
            };
        let task_check = m
            .requested_metadata
            .as_ref()
            .map(|_| (m.task_revision, m.scope_entity.clone()));
        let language = m.metadata.as_ref().map(|d| d.language.clone());
        let job = self.release.job;
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.release.probe = Some(job);
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = async {
                rt.sync_album_provider_contexts()
                    .await
                    .map_err(|e| e.to_string())?;
                if language.is_some_and(|l| l != metadata_language(&rt)) {
                    return Err("资料语言已变化".into());
                }
                let reader = rt.clone();
                let changed = tokio::task::spawn_blocking(move || {
                    let rt = reader;
                    if let Some(old) = personal
                        && identity::review::personal_stamp(rt.app().db())? != old
                    {
                        return Err(twilight_core::twilight_db::DbError::invalid_arg(
                            "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。",
                        ));
                    }
                    rt.app().album_browser().observe_display(&t)?;
                    let mut changed = None;
                    if let Some((rev, id)) = task_check {
                        let next = twilight_core::twilight_db::library::get_browse_revision(
                            rt.app().db(),
                            "metadataTasks",
                        )?;
                        if next != rev {
                            changed = Some((next, id));
                        }
                    }
                    Ok(changed)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
                if let Some((rev, id)) = changed {
                    let view = rt
                        .requested_metadata_view(&id, &metadata_language(&rt))
                        .await
                        .unwrap_or_else(|e| serde_json::json!({"error":e.to_string()}));
                    Ok(Some((rev, view)))
                } else {
                    Ok(None)
                }
            }
            .await;
            push_event(
                &events,
                AppEvent::Release(Box::new(Event::Check(job, result))),
            );
        })
        .detach();
    }
    pub(super) fn finish_release(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::Preview(job, out) if self.album_preview.job == job => {
                self.album_preview.pending = false;
                match out {
                    Ok(None) => {}
                    Ok(Some(p)) => {
                        let (t, p) = *p;
                        if let Some((subject, group, physical)) = &p.rating_subject {
                            self.bind_scoped_rating(
                                false,
                                Scope {
                                    entity_id: subject.clone(),
                                    release_id: group.clone(),
                                    token: t.clone(),
                                },
                                physical.clone(),
                                cx,
                            );
                        }
                        self.album_preview.token = Some(t);
                        self.album_preview.failed = false;
                        self.album_preview.requested =
                            (!p.entity.is_empty()).then(|| p.entity.clone());
                        self.album_preview.offset = p.subjects.offset;
                        if !p.project {
                            self.album_preview.base_release = self.album_preview.requested.clone();
                            self.album_preview.base_offset = p.subjects.offset;
                        }
                        self.local_pages.update(cx, |v, cx| {
                            v.model.album_metadata = Some(p);
                            v.model.album_metadata_error = None;
                            cx.notify();
                        });
                    }
                    Err(msg) => {
                        self.album_preview.token = None;
                        self.album_preview.failed = true;
                        self.local_pages.update(cx, |v, cx| {
                            v.model.album_metadata = None;
                            v.model.album_metadata_error = Some(msg);
                            cx.notify();
                        });
                    }
                }
                return;
            }
            Event::Read(j, r) if j == self.release.job => match r {
                Ok(mut m) => {
                    let selected = (!m.scope_entity.is_empty()).then(|| m.scope_entity.clone());
                    let base = (!m.parent.is_empty()).then(|| m.parent.clone());
                    if self.album_preview.project != m.project_layer
                        || self.album_preview.requested != selected
                        || self.album_preview.offset != m.subjects.offset
                        || self.album_preview.base_release != base
                    {
                        self.album_preview.project = m.project_layer;
                        self.album_preview.base_release = base;
                        self.album_preview.base_offset = m.release_offset;
                        self.set_preview_subject(selected, m.subjects.offset, cx);
                    }
                    m.editor = self.release.model.editor.clone();
                    m.source_editor = self.release.model.source_editor.clone();
                    if let Some(d) = &m.metadata {
                        for e in [&mut m.editor, &mut m.source_editor] {
                            if e.edit.is_none() && !e.reading {
                                continue;
                            }
                            if e.entity != d.entity || e.display_language != d.language {
                                *e = Default::default()
                            } else if e.revision != d.revision {
                                e.review = true
                            }
                        }
                    }
                    if let Some(s) = &m.sources
                        && let Some(r) = &s.release
                    {
                        self.bind_scoped_rating(
                            true,
                            Scope {
                                entity_id: m.parent.clone(),
                                release_id: r.id.clone(),
                                token: s.token.clone(),
                            },
                            r.entity_id.clone(),
                            cx,
                        );
                    }
                    self.release.model = *m;
                }
                Err(msg) => self.block_release(msg),
            },
            Event::ArtworkPicked(request, entity, result)
                if request == self.release.artwork_read =>
            {
                let m = &mut self.release.model;
                if m.tab != Tab::Curation
                    || !m.source_editor.reading
                    || m.source_editor.entity != entity
                {
                    return;
                }
                let e = &mut m.source_editor;
                e.reading = false;
                match result {
                    Ok(None) => {} // Dismissing the system file picker retains any previous draft.
                    outcome => {
                        use twilight_core::twilight_db::{
                            album_browse::metadata::Edit, personal_artwork::ArtworkEdit,
                        };
                        let image = match outcome {
                            Ok(image) => {
                                e.error.clear();
                                image
                            }
                            Err(error) => {
                                e.error = error;
                                None
                            }
                        };
                        e.edit = Some(Edit::Artwork(ArtworkEdit::Value(image)));
                        e.notice.clear();
                        e.providers = false;
                        e.focus_serial += 1;
                    }
                }
            }
            Event::MetadataWritten(j, provider, r) if j == self.release.job => {
                let e = if provider {
                    &mut self.release.model.source_editor
                } else {
                    &mut self.release.model.editor
                };
                e.saving = false;
                match r {
                    Ok(()) => {
                        use twilight_core::twilight_db::album_browse::metadata::Edit;
                        let msg = match &e.edit {
                            Some(Edit::Clear { .. }) => "已清空介绍",
                            Some(Edit::Reset) => "已恢复自动资料",
                            Some(Edit::Provider(_)) => "资料源首选已保存",
                            Some(Edit::Artwork(a)) => match a {
                                twilight_core::twilight_db::personal_artwork::ArtworkEdit::Value(_)=>"资料图片已保存",
                                twilight_core::twilight_db::personal_artwork::ArtworkEdit::Clear=>"已隐藏资料图片",
                                twilight_core::twilight_db::personal_artwork::ArtworkEdit::Reset=>"已恢复自动图片",
                            },
                            _ => "介绍已保存",
                        };
                        let seq = e.focus_serial + 1;
                        let artwork = matches!(e.edit, Some(Edit::Artwork(_)));
                        *e = Default::default();
                        e.return_to_artwork = artwork;
                        e.focus_serial = seq;
                        e.return_focus = true;
                        e.notice = msg.into();
                    }
                    Err(msg) => {
                        e.review = true;
                        e.error = format!("保存结果未确认，草稿已保留：{msg}");
                    }
                }
                let q = self.release_query(true);
                self.read_release(q, cx);
                return;
            }
            Event::IdentityPreview(j, r) if j == self.release.job => {
                let m = &mut self.release.model;
                m.busy = false;
                match r {
                    Ok(p) => {
                        m.identity_editor.preview = Some(p);
                        m.identity_editor.focus("compare");
                    }
                    Err(e) => {
                        m.identity_editor.invalid = true;
                        m.identity_editor.message = e;
                    }
                }
            }
            Event::Requested(j, update, r) if j == self.release.job => {
                let m = &mut self.release.model;
                m.identity_editor.saving = false;
                let (notice, error) = r.unwrap_or_else(|e| {
                    (
                        String::new(),
                        format!("提交结果未确认，请重新读取后核对：{e}"),
                    )
                });
                if update {
                    m.update_notice = notice;
                    m.update_error = error;
                    m.identity_editor.invalid = true;
                    m.identity_editor.message.clear();
                } else {
                    m.identity_editor.message = if error.is_empty() { notice } else { error };
                }
                let q = self.release_query(true);
                self.read_release(q, cx);
                return;
            }
            Event::IdentityWritten(j, r) if j == self.release.job => {
                let m = &mut self.release.model;
                m.busy = false;
                m.identity_editor.saving = false;
                m.identity_editor.close_comparison();
                m.identity_editor.invalid = true;
                m.identity_editor.message =
                    r.unwrap_or_else(|e| format!("操作结果未确认，请重新读取后核对：{e}"));
                m.identity_editor.focus("read");
                let q = self.release_query(true);
                self.read_release(q, cx);
                return;
            }
            Event::Check(j, r) if j == self.release.job => {
                self.release.probe = None;
                if let Ok(Some((rev, v))) = r {
                    self.release.model.task_revision = rev;
                    self.release.model.requested_metadata = Some(v);
                } else if let Err(msg) = r {
                    if self.release.model.tab == Tab::Curation
                        || self.release.model.review_title.is_some()
                    {
                        self.release.model.identity_editor.invalid = true;
                    }
                    if self.release.model.tab != Tab::Sources
                        || self.release.model.editor.edit.is_some()
                        || self.release.model.source_editor.edit.is_some()
                    {
                        let q = self.release_query(true);
                        self.read_release(q, cx);
                        return;
                    }
                    self.block_release(msg)
                } else {
                    return;
                }
            }
            Event::Played(j, unified, r) if j == self.release.job => {
                self.release.cancel = None;
                self.release.model.playing = None;
                match r {
                    Ok(v) if unified => self.release.model.result = Some(v),
                    Ok(_) => self.release.model.notice = "已按所选音源开始播放。".into(),
                    Err(msg) if msg.contains("已变化") || msg.contains("重新读取") => {
                        self.block_release(msg)
                    }
                    Err(msg) => self.release.model.error = msg,
                }
            }
            _ => return,
        }
        self.publish_release(cx);
    }
    fn block_release(&mut self, msg: String) {
        self.release.advance();
        let m = &mut self.release.model;
        m.busy = false;
        m.playing = None;
        m.blocked = true;
        m.subjects = Default::default();
        m.subject_token = None;
        m.metadata = None;
        m.page = None;
        m.sources = None;
        m.identity = None;
        m.candidates = None;
        m.history = None;
        m.result = None;
        m.error = msg;
    }
}

#[path = "album_identity_controller.rs"]
mod identity_review;
#[path = "album_prose_controller.rs"]
mod personal_metadata;
