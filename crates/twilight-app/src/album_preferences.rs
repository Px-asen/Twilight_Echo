//! Release preferences share the album target picker, not the rating editor's token or draft.
use super::*;
use twilight_core::twilight_db::{PreferenceState, music_preferences as db_pref};
use twilight_pages::album_rating::{AlbumPreferenceIntent as Intent, AlbumPreferenceModel as View};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    detail: db_pref::PreferenceDetail,
    revisions: (i64, i64),
}
pub(super) fn snapshot(db: &TwilightDb, id: &str, revisions: (i64, i64)) -> DbResult<Snapshot> {
    Ok(Snapshot {
        detail: db_pref::detail(db, id)?,
        revisions,
    })
}

#[derive(Default)]
pub(super) struct Editor {
    pub(super) generation: u64,
    pub(super) view: Option<View>,
    receipt: Option<Snapshot>,
}

#[derive(Debug, Clone)]
pub struct PreferenceEvent {
    generation: u64,
    pub(in crate::app_controller) submitted: Option<(PreferenceState, String)>,
    result: Result<Snapshot, String>,
}

#[derive(Debug)]
enum Job {
    Read,
    Write(Snapshot, PreferenceState),
}

impl Editor {
    pub(super) fn clear(&mut self) {
        self.generation += 1;
        self.view = None;
        self.receipt = None;
    }
    pub(super) fn withdraw(&mut self) {
        if let Some(v) = &mut self.view {
            self.generation += 1;
            v.generation = self.generation;
            v.ready = false;
            v.loading = false;
            v.saving = false;
            v.blocked = true;
            v.notice = None;
            v.error = Some("曲库已变化，请重新读取具体发行的偏好。".into());
            self.receipt = None;
        }
    }
    pub(super) fn observe(
        &mut self,
        epoch: u64,
        id: Option<&str>,
        result: Option<Result<Snapshot, String>>,
    ) {
        let (Some(id), Some(result)) = (id, result) else {
            self.clear();
            return;
        };
        if let Some(v) = &self.view
            && v.entity_id == id
        {
            // Reading ratings or history is never permission to rebase an unconfirmed preference.
            if epoch != self.generation || v.draft.is_some() || v.saving || v.loading {
                return;
            }
            if v.ready
                && result
                    .as_ref()
                    .ok()
                    .is_some_and(|s| self.receipt.as_ref() == Some(s))
            {
                return;
            }
        }
        self.generation += 1;
        self.view = Some(View {
            entity_id: id.into(),
            generation: self.generation,
            ..Default::default()
        });
        self.receipt = None;
        self.finish(PreferenceEvent {
            generation: self.generation,
            submitted: None,
            result,
        });
    }
    fn begin(&mut self, entity: &str, generation: u64, intent: Intent) -> Option<Job> {
        let v = self.view.as_mut()?;
        if v.entity_id != entity || generation != self.generation || v.loading || v.saving {
            return None;
        }
        let req = match intent {
            Intent::Refresh => Job::Read,
            Intent::DiscardDraft => {
                v.draft = None;
                v.notice = None;
                return None;
            }
            Intent::Set(_) | Intent::SaveDraft => {
                if !v.ready || v.blocked {
                    return None;
                }
                let state = match intent {
                    Intent::Set(s) => s,
                    _ => v.draft?,
                };
                let receipt = self.receipt.as_ref()?;
                if v.saved.unwrap_or(PreferenceState::None) == state {
                    v.draft = None;
                    return None;
                }
                v.draft = Some(state);
                Job::Write(receipt.clone(), state)
            }
        };
        self.generation += 1;
        v.generation = self.generation;
        v.loading = matches!(req, Job::Read);
        v.saving = !v.loading;
        v.ready = false;
        v.blocked = false;
        v.notice = None;
        v.error = None;
        self.receipt = None;
        Some(req)
    }
    fn finish(&mut self, event: PreferenceEvent) {
        if event.generation != self.generation {
            return;
        }
        let Some(v) = &mut self.view else { return };
        v.loading = false;
        v.saving = false;
        match event.result {
            Ok(s) if s.detail.entity_id == v.entity_id => {
                v.saved = s.detail.value.as_ref().map(|p| p.state);
                v.shared_identity = s.detail.scope == "identity";
                v.ready = true;
                v.blocked = false;
                v.error = None;
                if v.draft == Some(v.saved.unwrap_or(PreferenceState::None)) {
                    v.draft = None
                }
                v.notice = event.submitted.map(|(state, key)| {
                    if v.saved == Some(state) && s.detail.token.target_key == key {
                        "偏好已保存".into()
                    } else {
                        "已读取当前状态；偏好或身份已变化，请核对后再操作。".into()
                    }
                });
                self.receipt = Some(s);
            }
            Ok(_) => self.clear(),
            Err(error) => {
                v.ready = false;
                v.blocked = true;
                v.error = Some(error);
                v.notice = None;
                self.receipt = None;
            }
        }
    }
}

fn reread(
    rt: &TwilightRuntime,
    album: &str,
    entity: &str,
    bound: Option<&BoundRelease>,
) -> Result<Snapshot, String> {
    let db = rt.app().db();
    if let Some(b) = bound {
        b.target().map_err(|e| e.to_string())?;
        let s = snapshot(
            db,
            entity,
            (
                b.scope.token.content_revision,
                b.scope.token.catalog_revision,
            ),
        )
        .map_err(|e| e.to_string())?;
        b.browser.check(&b.scope.token).map_err(|e| e.to_string())?;
        return Ok(s);
    }
    let (revision, item) = rt.local_album_members(album).map_err(|e| e.to_string())?;
    let versions = ratings::album_revisions(db).map_err(|e| e.to_string())?;
    if versions.0 != revision {
        return Err("曲库已变化，请重新读取具体发行。".into());
    }
    if !ratings::album_release_targets(db, &item.members)
        .map_err(|e| e.to_string())?
        .iter()
        .any(|t| t.entity_id == entity)
    {
        return Err("这次发行已不在当前专辑中，请重新选择。".into());
    }
    let value = snapshot(db, entity, versions).map_err(|e| e.to_string())?;
    if ratings::album_revisions(db).map_err(|e| e.to_string())? != versions {
        return Err("曲库已变化，请重新读取具体发行。".into());
    }
    Ok(value)
}

impl TwilightDesktopApp {
    // A rating draft must not suppress updates of a clean preference (e.g. after a track favorite).
    pub(in crate::app_controller) fn refresh_clean_preference(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.album_rating.model else {
            return;
        };
        let Some(v) = &self.album_rating.preference.view else {
            return;
        };
        if v.loading
            || v.saving
            || v.draft.is_some()
            || m.selected_id.as_deref() != Some(&v.entity_id)
        {
            return;
        }
        let (album, entity, epoch) = (m.album_id.clone(), v.entity_id.clone(), v.generation);
        self.handle_album_preference(album, &entity, epoch, Intent::Refresh, cx);
    }
    pub(super) fn handle_album_preference(
        &mut self,
        album: String,
        id: &str,
        epoch: u64,
        intent: Intent,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let editor = &mut self.album_rating.preference;
        let job = editor.begin(id, epoch, intent);
        let generation = editor.generation;
        self.publish_rating(cx);
        let Some(job) = job else { return };
        let entity = id.to_owned();
        let bound = self
            .album_rating
            .source
            .as_ref()
            .and_then(|s| s.release.clone());
        let detail = self.is_inspector();
        let queue = self.event_queue.clone();
        let submitted = match &job {
            Job::Read => None,
            Job::Write(s, v) => Some((*v, s.detail.token.target_key.clone())),
        };
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                if let Job::Write(s, v) = job {
                    if let Some(b) = &bound {
                        b.target().map_err(|e| e.to_string())?;
                    }
                    db_pref::set_for_album(
                        rt.app().db(),
                        &entity,
                        &s.detail.token,
                        v,
                        now_epoch_ms(),
                        s.revisions.0,
                        s.revisions.1,
                    )
                    .map_err(|e| match e {
                        DbError::StaleRevision { .. } => {
                            "偏好或身份已变化，操作已保留，请重新读取核对。".to_string()
                        }
                        other => format!("保存结果未确认：{other}。操作已保留，请重新读取核对。"),
                    })?;
                    return reread(&rt, &album, &entity, bound.as_ref()).map_err(|e| {
                        format!("偏好已提交，但未能确认当前状态：{e}。请重新读取核对。")
                    });
                }
                reread(&rt, &album, &entity, bound.as_ref())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(
                &queue,
                AppEvent::AlbumPreference(
                    detail,
                    Box::new(PreferenceEvent {
                        generation,
                        submitted,
                        result,
                    }),
                ),
            );
        })
        .detach();
    }
    pub(in crate::app_controller) fn finish_album_preference(
        &mut self,
        event: PreferenceEvent,
        cx: &mut Context<Self>,
    ) {
        self.album_rating.preference.finish(event);
        self.publish_rating(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PreferenceState::{Ban, Favorite};

    fn read_state(id: &str, n: i64, state: Option<PreferenceState>) -> Snapshot {
        Snapshot {
            revisions: (1, 2),
            detail: db_pref::PreferenceDetail {
                entity_id: id.into(),
                kind: "release".into(),
                scope: "entity".into(),
                value: state.map(|s| db_pref::PreferenceValue {
                    state: s,
                    revision: n,
                    updated_at: n,
                }),
                token: db_pref::PreferenceToken {
                    preferences_revision: n,
                    link_revision: 0,
                    target_key: format!("release:{id}"),
                },
            },
        }
    }
    fn result(e: &mut Editor, data: Result<Snapshot, String>) {
        e.finish(PreferenceEvent {
            generation: e.generation,
            submitted: None,
            result: data,
        });
    }
    #[test]
    fn rating_reads_never_reauthorize_a_rejected_preference() {
        let mut e = Editor::default();
        e.observe(0, Some("a"), Some(Ok(read_state("a", 1, None))));
        assert!(matches!(
            e.begin("a", e.generation, Intent::Set(Ban)),
            Some(Job::Write(..))
        ));
        result(&mut e, Err("stale".into()));
        e.observe(
            e.generation,
            Some("a"),
            Some(Ok(read_state("a", 2, Some(Favorite)))),
        );
        assert_eq!(e.view.as_ref().unwrap().draft, Some(Ban));
        assert!(e.begin("a", e.generation, Intent::SaveDraft).is_none());
        assert!(matches!(
            e.begin("a", e.generation, Intent::Refresh),
            Some(Job::Read)
        ));
        result(&mut e, Ok(read_state("a", 2, Some(Favorite))));
        let Some(Job::Write(s, Ban)) = e.begin("a", e.generation, Intent::SaveDraft) else {
            panic!("explicit retry")
        };
        assert_eq!(s.detail.token.preferences_revision, 2);
        let old_epoch = e.generation - 1;
        result(&mut e, Ok(read_state("a", 3, Some(Ban))));
        e.observe(old_epoch, Some("a"), Some(Ok(read_state("a", 1, None))));
        assert_eq!(e.view.unwrap().saved, Some(Ban));
    }

    #[test]
    fn changing_releases_drops_old_completion_and_click() {
        let mut e = Editor::default();
        e.observe(0, Some("a"), Some(Ok(read_state("a", 1, None))));
        let click = e.generation;
        assert!(e.begin("a", click, Intent::Set(Ban)).is_some());
        let writing = e.generation;
        e.clear();
        e.observe(
            e.generation,
            Some("b"),
            Some(Ok(read_state("b", 2, Some(PreferenceState::None)))),
        );
        e.finish(PreferenceEvent {
            generation: writing,
            submitted: Some((Ban, "release:a".into())),
            result: Ok(read_state("a", 3, Some(Ban))),
        });
        assert!(e.begin("a", click, Intent::Set(Favorite)).is_none());
        let m = e.view.unwrap();
        assert_eq!(m.entity_id, "b");
        assert_eq!(m.saved, Some(PreferenceState::None));
        assert!(m.draft.is_none());
    }
}
