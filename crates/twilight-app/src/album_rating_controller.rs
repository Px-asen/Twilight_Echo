//! Release ratings belong to a concrete catalog entity, never a search filter or an album title.
use super::*;
use twilight_core::twilight_db::{
    DbError, DbResult, TwilightDb, collection_search::Item, music_ratings as ratings,
};
use twilight_pages::album_rating::{
    AlbumRatingAction, AlbumRatingHistory, AlbumRatingIntent, AlbumRatingModel, AlbumRatingTarget,
    PAGE_SIZE as PAGE,
};
#[path = "album_preferences.rs"]
mod preferences;
pub use preferences::PreferenceEvent;
#[path = "album_tags_controller.rs"]
mod tags;
pub use tags::TagEvent;
pub(in crate::app_controller) use tags::{TagSurface,Editor as TagEditor};

use twilight_core::twilight_db::album_browse::{Browser, Scope as ReleaseScope};
#[derive(Clone)]
struct BoundRelease {
    browser: Arc<Browser>,
    scope: ReleaseScope,
    representative: String,
}
impl BoundRelease {
    fn target(&self) -> DbResult<ratings::ReleaseTarget> {
        let s = &self.scope;
        let release = self
            .browser
            .sources(&s.entity_id, &s.release_id, 0, 1, &s.token)?
            .release
            .filter(|r| r.entity_id == self.representative)
            .ok_or_else(|| DbError::NotFound("所选具体发行已变化，请重新读取".into()))?;
        Ok(ratings::ReleaseTarget {
            entity_id: release.entity_id,
            title: release.title,
            artist: release.artist,
        })
    }
}
#[derive(Clone)]
struct AlbumSource {
    release: Option<BoundRelease>,
    item: Arc<Item>,
    library: i64,
}

#[derive(Clone, Debug)]
struct Receipt {
    entity: String,
    shared_identity: bool,
    token: ratings::RatingToken,
    revisions: (i64, i64),
}

#[derive(Default)]
pub(super) struct RatingState {
    inspector: bool,
    generation: u64,
    source: Option<AlbumSource>,
    model: Option<AlbumRatingModel>,
    receipt: Option<Receipt>,
    preference: preferences::Editor,
    tags: [tags::Editor; 2],
}

#[derive(Clone, Debug, Default)]
struct Read {
    offset: usize,
    selected: Option<String>,
    history: Option<usize>,
}

#[derive(Clone, Debug)]
struct Loaded {
    offset: usize,
    total: usize,
    targets: Vec<AlbumRatingTarget>,
    steps: Option<u8>,
    receipt: Option<Receipt>,
    history: Option<AlbumRatingHistory>,
    selected: Option<String>,
    rating_error: Option<String>,
    preference: Option<Result<preferences::Snapshot, String>>,
}

#[derive(Clone, Debug)]
pub struct RatingEvent {
    generation: u64,
    preference_generation: u64,
    pub(super) saved: bool,
    result: Result<Loaded, String>,
}

fn history_label(reason: &str, steps: Option<i64>, timestamp: i64) -> String {
    let reason = match reason {
        "set" => "设置评分",
        "clear" => "清除评分",
        "identity_carry" => "随身份带入",
        "identity_current" => "采用当前评分",
        "identity_clear" => "身份合并时清除",
        other => other,
    };
    let value = steps.map_or_else(|| "未评分".into(), |v| format!("{} 星", v as f64 / 2.));
    let time = chrono::DateTime::from_timestamp_millis(timestamp)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y/%m/%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    format!("{value} · {reason} · {time}")
}

fn read(db: &TwilightDb, source: &AlbumSource, query: &Read) -> DbResult<Loaded> {
    let versions = ratings::album_revisions(db)?;
    if source.library != versions.0 {
        return Err(DbError::StaleRevision {
            expected: source.library,
            actual: versions.0,
        });
    }
    // The complete album is authoritative even when the table below the header has zero matches.
    let targets = if let Some(s) = &source.release {
        vec![s.target()?]
    } else {
        ratings::album_release_targets(db, &source.item.members)?
    };
    let total = targets.len();
    let offset = if query.offset < total {
        query.offset
    } else {
        0
    };
    let targets: Vec<_> = targets
        .into_iter()
        .skip(offset)
        .take(PAGE)
        .map(|t| AlbumRatingTarget {
            id: t.entity_id,
            title: t.title,
            artist: t.artist,
        })
        .collect();
    let selected = targets
        .iter()
        .find(|t| Some(&t.id) == query.selected.as_ref())
        .or_else(|| if total == 1 { targets.first() } else { None });
    let mut steps = None;
    let mut history = None;
    let mut receipt = None;
    let selected = selected.map(|t| t.id.clone());
    let preference = selected
        .as_deref()
        .map(|id| preferences::snapshot(db, id, versions).map_err(|e| e.to_string()));
    let rating_result: DbResult<()> = (|| {
        let Some(id) = selected.as_ref() else {
            return Ok(());
        };
        let detail = ratings::detail(db, id)?;
        steps = detail.value.as_ref().and_then(|v| v.steps).map(|v| v as u8);
        if let Some(requested) = query.history {
            let mut page = ratings::history_at(db, id, &detail.token, requested, PAGE)?;
            let offset = if requested > 0 && requested >= page.total {
                page = ratings::history_at(db, id, &detail.token, 0, PAGE)?;
                0
            } else {
                requested
            };
            history = Some(AlbumRatingHistory {
                offset,
                total: page.total,
                rows: page
                    .items
                    .iter()
                    .map(|v| history_label(&v.reason, v.steps, v.updated_at))
                    .collect(),
            });
        }
        receipt = Some(Receipt {
            entity: id.clone(),
            shared_identity: detail.scope == "identity",
            token: detail.token,
            revisions: versions,
        });
        Ok(())
    })();
    if let Some(s) = &source.release {
        s.browser.check(&s.scope.token)?;
    }
    let end = ratings::album_revisions(db)?;
    if end != versions {
        let (expected, actual) = if end.0 != versions.0 {
            (versions.0, end.0)
        } else {
            (versions.1, end.1)
        };
        return Err(DbError::StaleRevision { expected, actual });
    }
    Ok(Loaded {
        targets,
        total,
        offset,
        steps,
        receipt,
        history,
        selected,
        rating_error: rating_result.err().map(|e| rating_error(e, false)),
        preference,
    })
}

fn rating_error(error: DbError, saving: bool) -> String {
    match (error, saving) {
        (DbError::StaleRevision { .. }, true) => {
            "评分、身份或曲库已变化。草稿已保留，请重新读取后再保存。".into()
        }
        (DbError::StaleRevision { .. }, false) => "曲库已变化，请重新读取评分。".into(),
        (e, true) => format!("未能核对保存结果：{e}。请重新读取后再决定是否保存。"),
        (e, false) => format!("评分读取失败：{e}"),
    }
}

impl TwilightDesktopApp {
    pub(super) fn rating_generation(&self) -> u64 {
        self.album_rating.generation
    }

    /// A playlist/favorite mutation can advance the catalog without changing album membership.
    /// Re-read a clean editor after that refresh; never silently rebase an unsaved draft.
    pub(super) fn refresh_clean_rating(&mut self, before: u64, cx: &mut Context<Self>) {
        if self.album_rating.generation != before {
            return;
        }
        if self
            .album_rating
            .model
            .as_ref()
            .is_some_and(|m| m.draft.is_none())
        {
            self.run_rating(self.rating_query(), None, cx);
        } else {
            self.refresh_clean_preference(cx);
        }
    }

    pub(super) fn rating_revision_audit(&self) -> Option<(i64, i64)> {
        self.album_rating.receipt.as_ref().map(|r| r.revisions)
    }

    // Each surface owns its selection, draft, cancellation handles and async generations.
    // All shared reducers are synchronous; workers capture the originating lane at dispatch.
    pub(super) fn rating_lane(&mut self, detail: bool, f: impl FnOnce(&mut Self)) {
        if detail {
            std::mem::swap(&mut self.album_rating, &mut self.inspector_rating);
        }
        f(self);
        if detail {
            std::mem::swap(&mut self.album_rating, &mut self.inspector_rating);
        }
    }
    pub(super) fn bind_scoped_rating(
        &mut self,
        inspector: bool,
        scope: ReleaseScope,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        let Some(mut source) = self.album_rating.source.clone() else {
            return;
        };
        let Some(root) = self.album_rating.model.as_ref() else {
            return;
        };
        let album = root.album_id.clone();
        if !inspector
            && root.target_total == 1
            && root.selected_id.as_deref() == Some(id.as_str())
            && source.release.is_none()
        {
            return;
        }
        let existing = (if inspector {
            &self.inspector_rating
        } else {
            &self.album_rating
        })
        .source
        .as_ref()
        .and_then(|s| s.release.as_ref());
        let same = existing.is_some_and(|b| {
            b.scope.entity_id == scope.entity_id
                && b.scope.release_id == scope.release_id
                && b.representative == id
        });
        if same
            && existing.is_some_and(|b| {
                let mut t = b.scope.token.clone();
                t.as_of = scope.token.as_of;
                t == scope.token
            })
        {
            return;
        }
        source.library = scope.token.content_revision;
        source.release = Some(BoundRelease {
            browser: rt.app().album_browser().clone(),
            scope,
            representative: id.clone(),
        });
        self.rating_lane(inspector, |app| {
            app.album_rating.inspector = inspector;
            if !same {
                app.album_rating.preference.clear();
                for e in &mut app.album_rating.tags {
                    e.clear()
                }
                app.album_rating.model = Some(AlbumRatingModel {
                    album_id: album,
                    ..Default::default()
                });
            }
            app.album_rating.source = Some(source);
            if same
                && let Some(m) = &mut app.album_rating.model
                && m.draft.is_some()
            {
                app.album_rating.generation += 1;
                app.album_rating.receipt = None;
                m.generation = app.album_rating.generation;
                m.busy = false;
                m.ready = false;
                m.error = Some("曲库或资料已变化。请重新读取评分并核对草稿。".into());
                app.publish_rating(cx);
                return;
            }
            let mut q = app.rating_query();
            q.selected = Some(id);
            app.run_rating(q, None, cx);
        });
    }
    fn is_inspector(&self) -> bool {
        self.album_rating.inspector
    }

    fn publish_rating(&mut self, cx: &mut Context<Self>) {
        if let Some(model) = &mut self.album_rating.model {
            model.tags = self.album_rating.tags[0].view.clone();
            model.detail_tags = self.album_rating.tags[1].view.clone();
            model.preference = self.album_rating.preference.view.clone();
        }
        let model = &self.album_rating.model;
        if self.is_inspector() {
            self.dialogs_host.update(cx, |v, cx| {
                v.model.album_rating = model.clone();
                cx.notify();
            });
        } else {
            self.local_pages.update(cx, |v, cx| {
                v.model.album_rating = model.clone();
                cx.notify();
            });
        }
    }

    pub(super) fn leave_album_rating(&mut self, cx: &mut Context<Self>) {
        if self.album_rating.model.take().is_some() {
            self.album_preview.leave_album();
            self.dismiss_rating_details(cx);
            self.dialogs_host.update(cx, |v, cx| {
                if v.model.active_dialog == Some(DialogKind::AlbumMetadata) {
                    v.model.active_dialog = None;
                    cx.notify();
                }
            });
            self.album_rating.generation += 1;
            self.album_rating.source = None;
            self.album_rating.receipt = None;
            self.album_rating.preference.clear();
            for e in &mut self.album_rating.tags {
                e.clear();
            }
            self.publish_rating(cx);
        }
    }

    pub(super) fn bind_album_rating(
        &mut self,
        id: String,
        item: Arc<Item>,
        library: i64,
        cx: &mut Context<Self>,
    ) {
        let same_album = self
            .album_rating
            .model
            .as_ref()
            .is_some_and(|m| m.album_id == id);
        if !same_album {
            // Invalidate outstanding preview reads before a different album can acquire its rating lane.
            self.album_preview.leave_album();
            self.local_pages.update(cx, |v, _| {
                v.model.album_metadata = None;
                v.model.album_metadata_error = None;
            });
        }
        if same_album
            && self
                .album_rating
                .source
                .as_ref()
                .is_some_and(|s| s.library == library && Arc::ptr_eq(&s.item, &item))
        {
            return;
        }
        let query = if same_album {
            self.album_rating.preference.withdraw();
            self.rating_query()
        } else {
            self.album_rating.preference.clear();
            for e in &mut self.album_rating.tags {
                e.clear();
            }
            self.album_rating.model = Some(AlbumRatingModel {
                album_id: id,
                ..Default::default()
            });
            Read::default()
        };
        let release = if same_album {
            self.album_rating
                .source
                .as_ref()
                .and_then(|s| s.release.clone())
        } else {
            None
        };
        self.album_rating.source = Some(AlbumSource {
            item,
            library,
            release,
        });
        if same_album
            && let Some(m) = self.album_rating.model.as_mut()
            && m.draft.is_some()
        {
            // A scan/reload replaced the underlying view while this edit was open.
            // Keep the user's choice, but only an explicit refresh may authorize a retry.
            self.album_rating.generation += 1;
            self.album_rating.receipt = None;
            m.generation = self.album_rating.generation;
            m.busy = false;
            m.ready = false;
            m.history = None;
            m.error = Some("曲库已变化。请重新读取评分并核对草稿。".into());
            self.publish_rating(cx);
            self.refresh_clean_preference(cx);
            return;
        }
        self.run_rating(query, None, cx);
    }

    fn rating_query(&self) -> Read {
        self.album_rating
            .model
            .as_ref()
            .map_or_else(Read::default, |m| Read {
                offset: m.target_offset,
                selected: m.selected_id.clone(),
                history: m.history.as_ref().map(|h| h.offset),
            })
    }

    fn run_rating(
        &mut self,
        query: Read,
        mutation: Option<(Receipt, Option<u8>)>,
        cx: &mut Context<Self>,
    ) {
        let (Some(rt), Some(source), Some(model)) = (
            self.runtime.clone(),
            self.album_rating.source.clone(),
            self.album_rating.model.as_mut(),
        ) else {
            return;
        };
        self.album_rating.generation += 1;
        let generation = self.album_rating.generation;
        let preference_generation = self.album_rating.preference.generation;
        self.album_rating.receipt = None;
        model.generation = generation;
        model.busy = true;
        model.ready = false;
        model.error = None;
        self.publish_rating(cx);
        let queue = self.event_queue.clone();
        let saved = mutation.is_some();
        let detail = self.is_inspector();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let db = rt.app().db();
                if let Some((r, value)) = mutation {
                    if let Some(b) = &source.release {
                        b.target()?;
                    }
                    ratings::set_for_album(
                        db,
                        &r.entity,
                        &r.token,
                        value.map(i64::from),
                        now_epoch_ms(),
                        r.revisions.0,
                        r.revisions.1,
                    )?;
                }
                read(db, &source, &query)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| rating_error(e, saved)));
            push_event(
                &queue,
                AppEvent::AlbumRating(
                    detail,
                    Box::new(RatingEvent {
                        generation,
                        preference_generation,
                        saved,
                        result,
                    }),
                ),
            );
        })
        .detach();
    }

    pub(super) fn finish_rating(&mut self, event: RatingEvent, cx: &mut Context<Self>) {
        if event.generation != self.album_rating.generation {
            return;
        }
        let Some(model) = self.album_rating.model.as_mut() else {
            return;
        };
        model.busy = false;
        match event.result {
            Ok(page) => {
                let id = page.selected;
                self.album_rating.preference.observe(
                    event.preference_generation,
                    id.as_deref(),
                    page.preference,
                );
                if (event.saved && page.rating_error.is_none()) || model.selected_id != id {
                    model.draft = None;
                }
                model.error = page.rating_error;
                model.selected_id = id;
                model.ready = page.receipt.is_some();
                model.shared_identity = page.receipt.as_ref().is_some_and(|r| r.shared_identity);
                model.saved_steps = page.steps;
                model.targets = page.targets;
                model.target_offset = page.offset;
                model.target_total = page.total;
                model.history = page.history;
                self.album_rating.receipt = page.receipt;
                if model.target_total == 0
                    && let Some(rt) = &self.runtime
                {
                    use twilight_core::catalog_index::CatalogIndexStatus;
                    match rt.app().catalog_index_status() {
                        CatalogIndexStatus::Indexing => model.busy = true,
                        CatalogIndexStatus::Failed { error } => {
                            model.error =
                                Some(format!("具体发行索引未完成：{error}。可重新读取以重试。"))
                        }
                        CatalogIndexStatus::ImportBlocked { error } => {
                            model.error =
                                Some(format!("旧资料导入未完成：{error}。请先重试资料导入。"))
                        }
                        _ => {}
                    }
                }
            }
            Err(message) => {
                if !event.saved {
                    self.album_rating.preference.withdraw();
                }
                model.ready = false;
                model.error = Some(message);
                model.history = None;
            }
        }
        self.sync_release_tags(cx);
        self.publish_rating(cx);
    }

    pub(super) fn dismiss_rating_details(&mut self, cx: &mut Context<Self>) {
        self.release.clear();
        self.inspector_rating.generation += 1;
        self.inspector_rating.model = None;
        self.inspector_rating.source = None;
        self.inspector_rating.receipt = None;
        self.inspector_rating.preference.clear();
        for e in &mut self.inspector_rating.tags {
            e.clear();
        }
        if self.dialogs_host.read(cx).model.album_rating.is_some() {
            self.dialogs_host.update(cx, |v, _| {
                v.model.album_rating = None;
                v.model.album_rating_title.clear();
            });
        }
    }

    pub(super) fn handle_album_rating(
        &mut self,
        action: AlbumRatingAction,
        cx: &mut Context<Self>,
    ) {
        let mut query = self.rating_query();
        let Some(model) = self.album_rating.model.as_mut() else {
            return;
        };
        if model.album_id != action.album_id
            || model.generation != action.generation
            || self.local_pages.read(cx).model.detail_section != LibraryDetailSection::AlbumDetail
        {
            return;
        }
        if let AlbumRatingIntent::Release(g, i) = action.intent {
            self.release_intent(g, i, cx);
            return;
        }
        if let AlbumRatingIntent::Tags {
            detail,
            generation,
            intent,
        } = action.intent
        {
            if let Some(id) = model.selected_id.clone() {
                self.handle_release_tags(TagSurface::Album(detail), &id, generation, intent, cx);
            }
            return;
        }
        if let AlbumRatingIntent::Preference { generation, intent } = action.intent {
            if let Some(id) = model.selected_id.clone() {
                self.handle_album_preference(action.album_id, &id, generation, intent, cx);
            }
            return;
        }
        if matches!(action.intent, AlbumRatingIntent::ManageVersions)
            && self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::AlbumMetadata)
        {
            self.open_release_version_manager(cx);
            return;
        }
        if model.busy
            && !matches!(
                action.intent,
                AlbumRatingIntent::OpenOverview
                    | AlbumRatingIntent::OpenCuration
                    | AlbumRatingIntent::OpenDetails
                    | AlbumRatingIntent::OpenIntroduction
            )
        {
            return;
        }
        match action.intent {
            AlbumRatingIntent::MetadataPick(id) => {
                if let Some(p) = self.local_pages.read(cx).model.album_metadata.as_ref()
                    && p.subjects.items.iter().any(|s| s.id == id)
                {
                    self.set_preview_subject(Some(id), p.subjects.offset, cx)
                }
            }
            AlbumRatingIntent::MetadataPage(n) => {
                if self
                    .local_pages
                    .read(cx)
                    .model
                    .album_metadata
                    .as_ref()
                    .is_some_and(|p| n < p.subjects.total)
                {
                    self.set_preview_subject(None, n, cx)
                }
            }
            AlbumRatingIntent::PreviewProject => {
                if self
                    .local_pages
                    .read(cx)
                    .model
                    .album_metadata
                    .as_ref()
                    .and_then(|p| p.detail.as_ref())
                    .is_some_and(|d| d.project_prose)
                {
                    self.album_preview.project = true;
                    self.set_preview_subject(None, 0, cx);
                }
            }
            AlbumRatingIntent::MetadataRetry => {
                self.retry_preview(cx);
            }
            AlbumRatingIntent::OpenDetails
            | AlbumRatingIntent::OpenOverview
            | AlbumRatingIntent::OpenIntroduction
            | AlbumRatingIntent::OpenCuration => {
                let expanded = matches!(action.intent, AlbumRatingIntent::OpenIntroduction);
                use twilight_pages::album_rating::ReleaseTab;
                let tab = match action.intent {
                    AlbumRatingIntent::OpenCuration => ReleaseTab::Curation,
                    AlbumRatingIntent::OpenDetails => ReleaseTab::Sources,
                    _ => ReleaseTab::Overview,
                };
                let album = model.album_id.clone();
                let title = self
                    .local_pages
                    .read(cx)
                    .model
                    .selected_album
                    .as_ref()
                    .map(|a| a.title.clone())
                    .unwrap_or_default();
                self.dialogs_host.update(cx, |v, cx| {
                    v.model.album_rating = Some(model.clone());
                    v.model.album_rating_title = title;
                    v.model.active_dialog = Some(DialogKind::AlbumMetadata);
                    cx.notify();
                });
                self.open_release_panel(album, tab, expanded, cx);
            }
            AlbumRatingIntent::Refresh => {
                if let Some(rt) = &self.runtime {
                    rt.app().retry_catalog_index();
                }
                if !self.is_inspector() {
                    self.refresh_search_library_detail(cx);
                }
                if self.album_rating.model.as_ref().is_some_and(|m| !m.busy) {
                    self.run_rating(query, None, cx);
                }
            }
            AlbumRatingIntent::Pick(id) if model.targets.iter().any(|t| t.id == id) => {
                if model.selected_id.as_deref() != Some(&id) {
                    self.album_rating.preference.clear();
                    for e in &mut self.album_rating.tags {
                        e.clear();
                    }
                }
                query.selected = Some(id);
                query.history = None;
                self.run_rating(query, None, cx);
            }
            AlbumRatingIntent::Targets(offset) if offset < model.target_total => {
                self.album_rating.preference.clear();
                for e in &mut self.album_rating.tags {
                    e.clear();
                }
                query.offset = offset;
                query.history = None;
                self.run_rating(query, None, cx);
            }
            AlbumRatingIntent::History(None) => {
                model.history = None;
                self.publish_rating(cx);
            }
            AlbumRatingIntent::History(Some(offset)) if model.ready => {
                query.history = Some(offset);
                self.run_rating(query, None, cx);
            }
            AlbumRatingIntent::Draft(v @ 1..=10) if model.ready => {
                model.draft = Some(Some(v));
                self.publish_rating(cx);
            }
            AlbumRatingIntent::DiscardDraft => {
                model.draft = None;
                self.publish_rating(cx);
            }
            intent @ (AlbumRatingIntent::Set(_) | AlbumRatingIntent::SaveDraft) if model.ready => {
                let value = match intent {
                    AlbumRatingIntent::Set(v) => Some(v),
                    _ => model.draft,
                };
                let Some(value) = value else {
                    return;
                };
                if value.is_some_and(|v| !(1..=10).contains(&v)) {
                    return;
                }
                if model.saved_steps == value {
                    model.draft = None;
                    self.publish_rating(cx);
                    return;
                }
                let Some(receipt) = self.album_rating.receipt.clone() else {
                    return;
                };
                model.draft = Some(value);
                query.history = query.history.map(|_| 0);
                self.run_rating(query, Some((receipt, value)), cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(count: usize) -> (TwilightDb, AlbumSource) {
        let db = TwilightDb::open_in_memory().unwrap();
        let ids: Vec<String> = (0..count).map(|i| format!("song-{i}")).collect();
        db.write(|tx| {
            for id in &ids {
                tx.execute("INSERT INTO tracks(id,logical_track_key,recording_key,sort_title_blob,sort_artist_blob,sort_album_blob)
                    VALUES(?1,?1,?1,X'',X'',X'')", [id])?;
                tx.execute("INSERT INTO catalog_entities VALUES(?1,'release','Same title','Artist','source')", [id])?;
                tx.execute("INSERT INTO catalog_sources VALUES(?1,?1,'local',?1,'rec',?1,NULL,'{}','indexed')", [id])?;
                tx.execute("INSERT INTO catalog_memberships VALUES('local',?1)", [id])?;
            }
            Ok(())
        }).unwrap();
        let source = AlbumSource {
            release: None,
            item: Arc::new(Item {
                summary: serde_json::json!({"id":"group"}),
                members: ids,
            }),
            library: ratings::album_revisions(&db).unwrap().0,
        };
        (db, source)
    }

    #[test]
    fn one_personal_domain_can_be_read_when_the_other_is_unavailable() {
        let (db, source) = album(1);
        db.write(|tx| {
            tx.execute_batch("DROP TABLE personal_rating_values")?;
            Ok(())
        })
        .unwrap();
        let result = read(&db, &source, &Read::default()).unwrap();
        assert!(result.rating_error.is_some() && result.receipt.is_none());
        assert_eq!(result.selected.as_deref(), Some("song-0"));
        assert!(result.preference.unwrap().is_ok());

        let (db, source) = album(1);
        db.write(|tx| {
            tx.execute_batch("DROP TABLE personal_preference_values")?;
            Ok(())
        })
        .unwrap();
        let result = read(&db, &source, &Read::default()).unwrap();
        assert!(result.preference.unwrap().is_err());
        assert!(result.rating_error.is_none() && result.receipt.is_some());
    }

    #[test]
    fn paged_targets_never_authorize_a_different_release() {
        let (db, source) = album(7);
        let mut query = Read::default();
        let first = read(&db, &source, &query).unwrap();
        assert_eq!((first.total, first.targets.len()), (7, 6));
        assert!(first.receipt.is_none());
        query.selected = Some("song-6".into());
        assert!(read(&db, &source, &query).unwrap().receipt.is_none());
        query.offset = PAGE;
        query.history = Some(0);
        let last = read(&db, &source, &query).unwrap();
        assert_eq!(last.receipt.unwrap().entity, "song-6");
        assert_eq!(last.history.unwrap().total, 0);
        query.selected = None;
        assert!(
            read(&db, &source, &query).unwrap().receipt.is_none(),
            "one row on the last page is not a unique album"
        );
        let stale = AlbumSource {
            library: source.library + 1,
            ..source
        };
        assert!(matches!(
            read(&db, &stale, &query),
            Err(DbError::StaleRevision { .. })
        ));
    }
}
