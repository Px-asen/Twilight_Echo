use super::album_rating_controller::{TagEditor, TagSurface};
use super::*;
use twilight_core::twilight_db::{
    PreferenceState, music_preferences as db, music_ratings::RecordingSelection,
};
use twilight_pages::{
    album_rating::{AlbumPreferenceIntent as I, AlbumPreferenceModel as View},
    dialogs::track_info::RecordingPersonalEdit,
};

#[derive(Default)]
pub(super) struct State {
    pub(super) tags: TagEditor,
    pub(super) scope: Option<RecordingSelection>,
    generation: u64,
    receipt: Option<(db::PreferenceDetail, (i64, i64))>,
}
fn key(s: &RecordingSelection) -> Option<(&str, &str, &str)> {
    Some((&s.provider, &s.track, &s.detail.as_ref()?.entity_id))
}
impl TwilightDesktopApp {
    pub(super) fn sync_recording_personal(&mut self, cx: &mut Context<Self>) {
        let host = &self.dialogs_host.read(cx).model;
        let next = (host.active_dialog == Some(DialogKind::TrackInfo))
            .then_some(&host.track_info.recording.selection)
            .filter(|s| s.detail.is_some());
        let same = next.and_then(key) == self.recording_personal.scope.as_ref().and_then(key);
        if same && (next.is_none() || host.track_info.personal_preference.is_some()) {
            return;
        }
        let scope = next.cloned();
        self.recording_personal.generation += 1;
        self.recording_personal.scope = scope.clone();
        self.recording_personal.receipt = None;
        self.recording_personal.tags.clear();
        if let Some(s) = scope {
            let id = s.detail.as_ref().unwrap().entity_id.clone();
            self.dialogs_host.update(cx, |h, cx| {
                h.model.track_info.personal_preference = Some(View {
                    entity_id: id.clone(),
                    generation: self.recording_personal.generation,
                    ..Default::default()
                });
                h.model.track_info.personal_tags = None;
                cx.notify();
            });
            self.apply_recording_preference(self.recording_personal.generation, I::Refresh, cx);
            self.bind_personal_tags(TagSurface::Recording, Some(id), cx);
        }
    }
    pub(super) fn handle_recording_personal(
        &mut self,
        provider: String,
        track: String,
        entity: String,
        edit: RecordingPersonalEdit,
        cx: &mut Context<Self>,
    ) {
        let host = &self.dialogs_host.read(cx).model;
        if host.active_dialog != Some(DialogKind::TrackInfo)
            || key(&host.track_info.recording.selection)
                != Some((provider.as_str(), track.as_str(), entity.as_str()))
        {
            return;
        }
        match edit {
            RecordingPersonalEdit::Preference(g, i) => self.apply_recording_preference(g, i, cx),
            RecordingPersonalEdit::Tags(g, i) => {
                self.handle_release_tags(TagSurface::Recording, &entity, g, i, cx)
            }
        }
    }
    fn apply_recording_preference(&mut self, epoch: u64, intent: I, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(scope) = self.recording_personal.scope.clone() else {
            return;
        };
        let Some(mut v) = self
            .dialogs_host
            .read(cx)
            .model
            .track_info
            .personal_preference
            .clone()
        else {
            return;
        };
        if epoch != v.generation || v.loading || v.saving {
            return;
        }
        if matches!(intent, I::DiscardDraft) {
            v.draft = None;
            v.notice = None;
            self.dialogs_host.update(cx, |h, cx| {
                h.model.track_info.personal_preference = Some(v);
                cx.notify();
            });
            return;
        }
        let next = match intent {
            I::Set(s) => Some(s),
            I::SaveDraft => v.draft,
            _ => None,
        };
        if next.is_some() && (!v.ready || v.blocked) {
            return;
        }
        if matches!(intent, I::SaveDraft) && next.is_none() {
            return;
        }
        self.recording_personal.generation += 1;
        let serial = self.recording_personal.generation;
        v.generation = serial;
        v.saving = next.is_some();
        v.loading = next.is_none();
        v.ready = false;
        v.error = None;
        v.notice = None;
        if let Some(s) = next {
            v.draft = Some(s);
        }
        self.dialogs_host.update(cx, |h, cx| {
            h.model.track_info.personal_preference = Some(v);
            cx.notify();
        });
        let receipt = self.recording_personal.receipt.take();
        // Reconciling a populated favorite playlist may read many retained source snapshots.
        // Keep it on the background executor; a closed or retargeted dialog ignores late receipts.
        let returning = scope.clone();
        let job = cx.background_executor().spawn(async move {
            let db = rt.app().db();
            if let Some(s) = next {
                let (old, versions) = receipt.ok_or_else(|| {
                    twilight_core::twilight_db::DbError::invalid_arg("请重新读取偏好")
                })?;
                db::set_recording_preference(db, &scope, &old.token, versions, s, now_epoch_ms())?;
            }
            db::recording_preference(db, &scope)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |app, cx| {
                if app.recording_personal.generation != serial {
                    return;
                }
                let model = &app.dialogs_host.read(cx).model;
                if model.active_dialog != Some(DialogKind::TrackInfo)
                    || key(&model.track_info.recording.selection) != key(&returning)
                {
                    return;
                }
                let Some(mut v) = model.track_info.personal_preference.clone() else {
                    return;
                };
                v.saving = false;
                v.loading = false;
                let wrote = result.is_ok() && next.is_some();
                match result {
                    Ok((d, rev)) => {
                        v.saved = d.value.as_ref().map(|v| v.state);
                        v.shared_identity = d.scope == "identity";
                        v.ready = true;
                        v.blocked = false;
                        v.error = None;
                        v.notice = next.map(|_| "偏好已保存".into());
                        if v.draft == Some(v.saved.unwrap_or(PreferenceState::None)) {
                            v.draft = None;
                        }
                        app.recording_personal.receipt = Some((d, rev));
                    }
                    Err(e) => {
                        v.ready = false;
                        v.blocked = true;
                        v.error = Some(format!("{e}。请重新读取偏好后再决定是否保存。"));
                        v.notice = None;
                    }
                }
                app.dialogs_host.update(cx, |h, cx| {
                    h.model.track_info.personal_preference = Some(v);
                    cx.notify();
                });
                if wrote {
                    app.refresh_library_preserving_selection(cx);
                }
            });
        })
        .detach();
    }
}
