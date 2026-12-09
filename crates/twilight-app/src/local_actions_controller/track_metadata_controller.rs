use super::*;
use identity::review::{self, Choices, Decision, Origin, Request};
use serde_json::{Value, json};
use twilight_core::twilight_db::{
    self as db,
    catalog::{self, CatalogContext, CatalogKind, CatalogQuery},
    metadata_work, music_identity as identity,
    music_ratings::{self, RecordingSelection, ReleaseTarget},
};
use twilight_pages::{
    album_rating::{IdentityIntent as I, ReleaseIntent, ReleaseTab},
    dialogs::track_info::track_metadata_view::{Action, Model},
};

fn language(rt: &TwilightRuntime) -> String {
    rt.app()
        .settings()
        .snapshot()
        .music_identification
        .language
        .unwrap_or_else(|| {
            if rt.app().resolved_locale().tag() == "en-US" {
                "en"
            } else {
                "zh-Hans"
            }
            .into()
        })
}
fn read(
    database: &db::TwilightDb,
    m: &mut Model,
    lang: &str,
    offset: usize,
    selected: Option<&str>,
    credits: usize,
    fenced: bool,
) -> db::DbResult<()> {
    let mut query = CatalogQuery::new(CatalogKind::Recording);
    query.context = Some(CatalogContext::Track {
        provider: m.selection.provider.clone(),
        id: m.selection.track.clone(),
    });
    query.source = Some(m.selection.provider.clone());
    query.offset = offset;
    query.limit = 6;
    if fenced && offset != m.selection.offset {
        query.revision = Some(m.selection.revisions.1);
    }
    let mut page = catalog::query(database, &query)?;
    if page.offset > 0 && page.offset >= page.total {
        query.offset = 0;
        query.revision = None;
        page = catalog::query(database, &query)?;
    }
    m.samples.clear();
    for e in &page.items {
        let sources = catalog::sources(database, &e.id, Some(page.revision), 0, 1)?;
        if let Some(s) = sources.items.first() {
            let sample = [
                s.track["title"].as_str().unwrap_or(""),
                s.track["album"].as_str().unwrap_or(""),
                s.provider.as_str(),
            ]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            m.samples.insert(e.id.clone(), sample);
        }
    }
    let chosen = page
        .items
        .iter()
        .find(|e| Some(e.id.as_str()) == selected)
        .or_else(|| {
            if page.total == 1 {
                page.items.first()
            } else {
                None
            }
        });
    let next = RecordingSelection {
        provider: m.selection.provider.clone(),
        track: m.selection.track.clone(),
        revisions: (
            db::library::get_browse_revision(database, "library")?,
            page.revision,
        ),
        offset: page.offset,
        total: page.total,
        detail: chosen
            .map(|e| music_ratings::recording_detail(database, &e.id))
            .transpose()?,
        items: page
            .items
            .into_iter()
            .map(|e| ReleaseTarget {
                entity_id: e.id,
                title: e.title,
                artist: e.artist,
            })
            .collect(),
    };
    let id = next.detail.as_ref().map(|d| d.entity_id.clone());
    let same = id.as_deref() == m.review.identity.as_ref().map(|d| d.entity_id.as_str());
    m.selection = next;
    m.stamp = Some(stamp(database)?);
    m.language = lang.into();
    m.error.clear();
    if !same {
        m.review = twilight_pages::album_rating::ReleaseModel {
            generation: m.review.generation,
            tab: ReleaseTab::Curation,
            ..Default::default()
        };
        m.exploration = None;
    }
    let revision = if fenced {
        m.credits["revision"].clone()
    } else {
        Value::Null
    };
    m.detail = Value::Null;
    m.credits = Value::Null;
    let Some(id) = id else { return Ok(()) };
    let payload = metadata_work::execute(
        database,
        metadata_work::Command::TrackMetadataRead,
        json!([id, lang, m.selection.provider, credits, revision]),
    )?;
    m.detail = payload["detail"].clone();
    m.credits = payload["credits"].clone();
    m.review.scope_entity = id.clone();
    m.review.tab = ReleaseTab::Curation;
    m.review.identity = Some(identity::detail(database, &id)?);
    m.review.identity_editor.entity = id.clone();
    m.review.identity_editor.personal_stamp = Some(review::personal_stamp(database)?);
    m.review.candidates = Some(identity::candidates(
        database,
        &id,
        Some(m.review.identity_editor.filter()),
        m.review.identity_editor.offset,
        6,
    )?);
    if m.review.identity_editor.offset > 0
        && m.review
            .candidates
            .as_ref()
            .is_some_and(|p| m.review.identity_editor.offset >= p.total)
    {
        m.review.identity_editor.offset = 0;
        m.review.candidates = Some(identity::candidates(
            database,
            &id,
            Some(m.review.identity_editor.filter()),
            0,
            6,
        )?);
    }
    if let Some(history) = &m.review.history {
        m.review.history = Some(identity::history(database, &id, history.offset, 6)?);
    }
    Ok(())
}
fn stamp(database: &db::TwilightDb) -> db::DbResult<[i64; 5]> {
    database.read(|c|Ok(c.query_row("SELECT (SELECT revision FROM browse_revisions WHERE scope='library'),(SELECT revision FROM browse_revisions WHERE scope='catalog'),(SELECT revision FROM browse_revisions WHERE scope='metadata'),(SELECT revision FROM browse_revisions WHERE scope='ratings'),(SELECT revision FROM browse_revisions WHERE scope='preferences')",[],|r|Ok([r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?]))?))
}
fn refresh(database: &db::TwilightDb, m: &mut Model, lang: &str) -> db::DbResult<()> {
    let id = m.selection.detail.as_ref().map(|d| d.entity_id.clone());
    read(
        database,
        m,
        lang,
        m.selection.offset,
        id.as_deref(),
        0,
        false,
    )
}
impl TwilightDesktopApp {
    pub(crate) fn open_track_metadata(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_domain.curation.track_info_epoch =
            self.local_domain.curation.track_info_epoch.wrapping_add(1);
        let generation = self.local_domain.curation.track_info_epoch;
        self.dialogs_host.update(cx, |h, cx| {
            h.track_exploration = None;
            let scope = &h.model.track_info.recording.selection;
            let mut m = Model {
                selection: RecordingSelection {
                    provider: scope.provider.clone(),
                    track: scope.track.clone(),
                    ..Default::default()
                },
                ..Default::default()
            };
            m.review.generation = generation;
            m.review.tab = ReleaseTab::Curation;
            if let Err(e) = read(rt.app().db(), &mut m, &language(&rt), 0, None, 0, false) {
                m.error = e.to_string();
            }
            h.model.track_info.metadata = m;
            cx.notify();
        });
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let active = weak
                    .update(cx, |s, cx| {
                        let h = s.dialogs_host.read(cx);
                        h.model.active_dialog == Some(DialogKind::TrackInfo)
                            && h.model.track_info.metadata.review.generation == generation
                    })
                    .unwrap_or(false);
                if !active {
                    return;
                }
                let database = rt.app().db().clone();
                let next = cx
                    .background_executor()
                    .spawn(async move { stamp(&database) })
                    .await;
                let lang = language(&rt);
                if weak
                    .update(cx, |s, cx| {
                        let h = s.dialogs_host.read(cx);
                        let mut m = h.model.track_info.metadata.clone();
                        if h.model.active_dialog != Some(DialogKind::TrackInfo)
                            || m.review.generation != generation
                            || m.review.busy
                        {
                            return;
                        }
                        let Ok(next) = next else { return };
                        let changed = m.stamp != Some(next);
                        let language_changed = m.language != lang;
                        if !changed && !language_changed {
                            return;
                        }
                        let metadata_changed =
                            m.stamp.is_none_or(|before| before[..3] != next[..3]);
                        if metadata_changed || language_changed {
                            let review = m.review.clone();
                            if let Err(e) = refresh(rt.app().db(), &mut m, &lang) {
                                m.error = e.to_string();
                            }
                            if m.review.scope_entity == review.scope_entity {
                                m.review = review;
                            }
                        }
                        if changed {
                            m.review.identity_editor.close_comparison();
                            m.review.identity_editor.invalid = true;
                        }
                        m.stamp = Some(next);
                        m.language = lang.clone();
                        s.publish_track_metadata(m, cx);
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }
    fn publish_track_metadata(&mut self, m: Model, cx: &mut Context<Self>) {
        self.dialogs_host.update(cx, |h, cx| {
            h.model.track_info.metadata = m;
            cx.notify();
        });
    }
    pub(super) fn handle_track_metadata(
        &mut self,
        provider: String,
        track: String,
        generation: u64,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        let h = self.dialogs_host.read(cx);
        let mut m = h.model.track_info.metadata.clone();
        if h.model.active_dialog != Some(DialogKind::TrackInfo)
            || m.selection.provider != provider
            || m.selection.track != track
            || m.review.generation != generation
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let database = rt.app().db();
        let lang = language(&rt);
        if let Action::Explore(reference) = &action {
            if !m.credits["items"].as_array().is_some_and(|rows| {
                rows.iter()
                    .any(|r| r["personRef"] == *reference || r["targetRef"] == *reference)
            }) {
                return;
            }
            let reference = reference.clone();
            m.exploration = Some(reference.clone());
            let panel = cx.new(|cx| {
                twilight_pages::local_pages::people_search::Panel::for_reference(
                    rt.clone(),
                    reference,
                    cx,
                )
            });
            self.dialogs_host.update(cx, |h, cx| {
                h.track_exploration = Some(panel);
                h.model.track_info.metadata = m;
                cx.notify();
            });
            return;
        }
        if matches!(action, Action::CloseExploration) {
            m.exploration = None;
            self.dialogs_host.update(cx, |h, cx| {
                h.track_exploration = None;
                h.model.track_info.metadata = m;
                cx.notify();
            });
            return;
        }
        if m.review.busy {
            return;
        }
        let result = (|| -> db::DbResult<bool> {
            match action {
                Action::Refresh => {
                    let review = m.review.clone();
                    refresh(database, &mut m, &lang)?;
                    if m.review.scope_entity == review.scope_entity {
                        m.review = review;
                    }
                }
                Action::Targets(offset) => {
                    read(database, &mut m, &lang, offset, None, 0, true)?;
                }
                Action::Select(id) => {
                    if !m.selection.items.iter().any(|i| i.entity_id == id) {
                        return Ok(false);
                    }
                    let offset = m.selection.offset;
                    read(database, &mut m, &lang, offset, Some(&id), 0, false)?;
                }
                Action::Credits(offset) => {
                    let review = m.review.clone();
                    let id = m.selection.detail.as_ref().map(|d| d.entity_id.clone());
                    let targets = m.selection.offset;
                    read(
                        database,
                        &mut m,
                        &lang,
                        targets,
                        id.as_deref(),
                        offset,
                        true,
                    )?;
                    if m.review.scope_entity == review.scope_entity {
                        m.review = review;
                    }
                }
                Action::Review(ReleaseIntent::History(page)) => {
                    m.review.history = page
                        .map(|p| identity::history(database, &m.review.scope_entity, p, 6))
                        .transpose()?;
                }
                Action::Review(ReleaseIntent::Identity(i)) => {
                    let Some(d) = m.review.identity.clone() else {
                        return Ok(false);
                    };
                    let entity = d.entity_id.clone();
                    let revision = d.link.as_ref().map_or(0, |l| l.revision);
                    match i {
                        I::OpenReference(r) => {
                            if (d.references.contains(&r)
                                || m.review.identity_editor.preview.as_ref().is_some_and(|p| {
                                    p.references.contains(&r) || p.current.references.contains(&r)
                                })
                                || m.review.history.as_ref().is_some_and(|h| {
                                    h.items.iter().any(|i| i.references.contains(&r))
                                }))
                                && let Some(url) = r.public_url()
                            {
                                cx.open_url(&url)
                            }
                            return Ok(false);
                        }
                        I::Read => {
                            if m.review.identity_editor.invalid {
                                m.review.identity_editor.message =
                                    "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。".into();
                            }
                            m.review.identity_editor.close_comparison();
                            m.review.identity_editor.invalid = false;
                            m.review.identity_editor.focus("read");
                            refresh(database, &mut m, &lang)?;
                        }
                        I::Cancel => {
                            let history =
                                m.review.identity_editor.preview.as_ref().is_some_and(|p| {
                                    matches!(p.request.origin, Origin::History { .. })
                                });
                            m.review.identity_editor.close_comparison();
                            m.review.identity_editor.focus(if history {
                                "history"
                            } else {
                                "read"
                            });
                        }
                        I::Identify => {
                            m.review.busy = true;
                            m.review.identity_editor.saving = true;
                            let rt = rt.clone();
                            let task = gpui_tokio::Tokio::spawn(cx, async move {
                                rt.identify_requested_entity(&entity)
                                    .await
                                    .map_err(|e| e.to_string())
                            });
                            cx.spawn(async move |weak, cx| {
                                let result = task.await.map_err(|e| e.to_string()).and_then(|v| v);
                                let _ = weak.update(cx, |s, cx| {
                                    let h = s.dialogs_host.read(cx);
                                    let mut m = h.model.track_info.metadata.clone();
                                    if h.model.active_dialog != Some(DialogKind::TrackInfo)
                                        || m.review.generation != generation
                                        || m.selection.provider != provider
                                        || m.selection.track != track
                                    {
                                        return;
                                    }
                                    m.review.busy = false;
                                    m.review.identity_editor.saving = false;
                                    m.review.identity_editor.message = match result {
                                        Ok(_) => "已提交后台识别；结果到达后可在此复核".into(),
                                        Err(e) => e,
                                    };
                                    s.publish_track_metadata(m, cx);
                                });
                            })
                            .detach();
                        }
                        _ if m.review.identity_editor.invalid => return Ok(false),
                        I::Menu(open) => {
                            let ed = &mut m.review.identity_editor;
                            if open {
                                ed.highlight = match ed.filter() {
                                    "rejected" => 1,
                                    "confirmed" => 2,
                                    _ => 0,
                                }
                            }
                            ed.menu = open;
                        }
                        I::Highlight(n) if m.review.identity_editor.menu && n < 3 => {
                            m.review.identity_editor.highlight = n
                        }
                        I::Filter(f)
                            if matches!(f.as_str(), "candidate" | "confirmed" | "rejected") =>
                        {
                            let ed = &mut m.review.identity_editor;
                            ed.filter = f;
                            ed.offset = 0;
                            ed.close_comparison();
                            refresh(database, &mut m, &lang)?;
                        }
                        I::Page(n) if m.review.candidates.as_ref().is_some_and(|p| n < p.total) => {
                            m.review.identity_editor.offset = n;
                            refresh(database, &mut m, &lang)?;
                        }
                        I::Candidate(index) => {
                            if let Some(c) = m
                                .review
                                .candidates
                                .as_ref()
                                .and_then(|p| p.items.get(index))
                                && let (Some(id), Some(version)) =
                                    (c["id"].as_str(), c["revision"].as_i64())
                            {
                                let request = Request {
                                    entity,
                                    link_revision: revision,
                                    origin: Origin::Candidate {
                                        id: id.into(),
                                        revision: version,
                                    },
                                };
                                m.review.identity_editor.close_comparison();
                                m.review.identity_editor.preview =
                                    Some(Box::new(review::preview(database, &request)?));
                            }
                        }
                        I::Historical(seq) => {
                            if let Some(h) = &m.review.history
                                && h.items.iter().any(|i| i.seq == seq && i.has_snapshot)
                            {
                                let request = Request {
                                    entity,
                                    link_revision: h.link_revision,
                                    origin: Origin::History {
                                        seq,
                                        input_version: h.input_version.clone(),
                                    },
                                };
                                m.review.identity_editor.close_comparison();
                                m.review.identity_editor.preview =
                                    Some(Box::new(review::preview(database, &request)?));
                            }
                        }
                        I::Choice(rating, choice) => {
                            let ed = &mut m.review.identity_editor;
                            if let Some(p) = &ed.preview
                                && let Some(impact) = if rating { &p.rating } else { &p.preference }
                                && impact.conflict
                                && (matches!(choice.as_str(), "current" | "target" | "clear")
                                    || !rating
                                        && choice.strip_prefix("related:").is_some_and(|id| {
                                            impact.related.iter().any(|r| r.entity == id)
                                        }))
                            {
                                if rating {
                                    ed.choices.rating = Some(choice)
                                } else {
                                    ed.choices.preference = Some(choice)
                                }
                            }
                        }
                        I::Detach if d.link.as_ref().is_some_and(|l| l.state == "confirmed") => {
                            m.review.identity_editor.close_comparison();
                            m.review.identity_editor.detaching = true;
                            m.review.identity_editor.focus("detach");
                        }
                        I::DetachNow if m.review.identity_editor.detaching => {
                            if let (Some(link), Some(stamp)) =
                                (&d.link, m.review.identity_editor.personal_stamp)
                            {
                                identity::detach_reviewed(
                                    database,
                                    &link.id,
                                    link.revision,
                                    stamp,
                                    now_epoch_ms(),
                                )?;
                                m.review.identity_editor.close_comparison();
                                m.review.identity_editor.message = "已解除身份关联".into();
                                refresh(database, &mut m, &lang)?;
                                return Ok(true);
                            }
                        }
                        I::Commit(decision) => {
                            let ed = &mut m.review.identity_editor;
                            let Some(p) = ed.preview.clone() else {
                                return Ok(false);
                            };
                            if !match decision {
                                Decision::Confirm => ed.can_confirm(),
                                Decision::Attach => p.attach,
                                Decision::Reject => p.can_reject(),
                            } {
                                return Ok(false);
                            }
                            let mut choices = Choices::default();
                            if decision == Decision::Confirm {
                                let choice = |i: &Option<review::Impact>, v: &Option<String>| {
                                    i.as_ref().map(|i| {
                                        v.clone().unwrap_or_else(|| {
                                            if i.action == "carry" {
                                                "current"
                                            } else {
                                                "target"
                                            }
                                            .into()
                                        })
                                    })
                                };
                                choices.rating = choice(&p.rating, &ed.choices.rating);
                                choices.preference = choice(&p.preference, &ed.choices.preference);
                            }
                            review::decide(database, &p, decision, &choices, now_epoch_ms())?;
                            ed.close_comparison();
                            ed.message = match decision {
                                Decision::Reject => "候选已拒绝；可在“已拒绝”中重新复核",
                                Decision::Attach => "已补充网易云引用，原身份与资料保留",
                                Decision::Confirm
                                    if matches!(p.request.origin, Origin::History { .. }) =>
                                {
                                    "历史关联已恢复"
                                }
                                Decision::Confirm => "身份关联已确认",
                            }
                            .into();
                            refresh(database, &mut m, &lang)?;
                            return Ok(true);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            Ok(false)
        })();
        let changed = match result {
            Ok(v) => v,
            Err(e) => {
                m.error = e.to_string();
                m.review.identity_editor.invalid = true;
                false
            }
        };
        if m.exploration.is_none() {
            self.dialogs_host
                .update(cx, |h, _| h.track_exploration = None);
        }
        self.publish_track_metadata(m, cx);
        if changed {
            self.dialogs_host.update(cx, |h, cx| {
                h.model.track_info.personal_preference = None;
                h.model.track_info.personal_tags = None;
                h.model.track_info.recording.apply(
                    database,
                    twilight_core::recording_editor::RecordingEdit::Refresh,
                    now_epoch_ms(),
                );
                cx.notify();
            });
            self.sync_recording_personal(cx);
            self.refresh_library_preserving_selection(cx);
        }
    }
}
