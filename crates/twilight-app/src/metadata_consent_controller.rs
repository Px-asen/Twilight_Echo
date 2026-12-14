//! The pending first-import choice is offered only for a ready, published
//! catalog. A settings write, not closing the overlay, settles that choice.
use super::*;
use std::time::{Duration, Instant};
#[derive(Debug, Clone)]
pub enum Event {
    Read(u64, Result<(i64, bool), String>),
    Saved(Result<(), String>),
}
#[derive(Default)]
pub(super) struct State {
    serial: u64,
    reading: bool,
    revision: Option<i64>,
    last: Option<Instant>,
    has_music: bool,
}
impl State {
    pub(super) fn invalidate(&mut self) {
        self.revision = None;
        self.last = None;
        self.serial += 1;
        self.reading = false
    }
}
impl TwilightDesktopApp {
    fn consent_ready(&self, cx: &Context<Self>) -> bool {
        let Some(rt) = &self.runtime else {
            return false;
        };
        let s = rt.app().settings().snapshot();
        s.music_identification.setup.as_deref() == Some("pending")
            && self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::OnboardingWizard)
            && !self.welcome_active()
            && !rt.app().scan_service().snapshot().state.is_active()
            && matches!(
                rt.app().catalog_index_status(),
                twilight_core::catalog_index::CatalogIndexStatus::Ready
            )
    }
    pub(super) fn observe_metadata_consent(&mut self, cx: &mut Context<Self>) {
        let model = &self.dialogs_host.read(cx).model.metadata_consent;
        if model.saving {
            return;
        }
        if !self.consent_ready(cx) {
            if self.consent.reading {
                self.consent.serial += 1;
                self.consent.reading = false
            }
            self.consent.revision = None;
            self.consent.last = None;
            if model.visible {
                self.dialogs_host.update(cx, |v, cx| {
                    v.model.metadata_consent = Default::default();
                    cx.notify()
                });
                cx.notify();
            }
            return;
        }
        if model.visible
            || self.consent.reading
            || self
                .consent
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        let Some(rt) = &self.runtime else { return };
        let db = rt.app().db().clone();
        let events = self.event_queue.clone();
        let s = &mut self.consent;
        s.reading = true;
        s.last = Some(Instant::now());
        s.serial += 1;
        let (id, previous, has_music) = (s.serial, s.revision, s.has_music);
        gpui_tokio::Tokio::spawn(cx,async move{
            let r=tokio::task::spawn_blocking(move||db.read(|c|{
                let tx=c.unchecked_transaction()?;let revision:i64=tx.query_row("SELECT revision FROM browse_revisions WHERE scope='catalog'",[],|r|r.get(0))?;
                let has=if previous==Some(revision){has_music}else{tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording')",[],|r|r.get(0))?};tx.commit()?;Ok((revision,has))
            })).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
            push_event(&events,AppEvent::MetadataConsent(Event::Read(id,r)));
        }).detach()
    }
    pub(super) fn finish_metadata_consent(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Read(id, r) if self.consent.serial == id => {
                self.consent.reading = false;
                let Ok((rev, has)) = r else { return };
                if !self.consent_ready(cx) {
                    return;
                }
                self.consent.revision = Some(rev);
                self.consent.has_music = has;
                if has {
                    self.dialogs_host.update(cx, |v, cx| {
                        v.model.metadata_consent.visible = true;
                        cx.notify()
                    });
                    cx.notify();
                }
            }
            Event::Saved(r) => {
                self.dialogs_host.update(cx, |v, cx| {
                    let m = &mut v.model.metadata_consent;
                    m.saving = false;
                    match r {
                        Ok(()) => *m = Default::default(),
                        Err(e) => m.error = format!("未能保存，请重试：{e}"),
                    };
                    cx.notify()
                });
                self.refresh_settings_projection();
                cx.notify();
            }
            _ => {}
        }
    }
    pub(super) fn choose_metadata_consent(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let m = &self.dialogs_host.read(cx).model.metadata_consent;
        if !m.visible || m.saving || !self.consent_ready(cx) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let events = self.event_queue.clone();
        self.dialogs_host.update(cx, |v, cx| {
            v.model.metadata_consent.saving = true;
            v.model.metadata_consent.error.clear();
            cx.notify()
        });
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = rt
                .choose_metadata_setup(enabled)
                .await
                .map_err(|e| e.to_string());
            push_event(&events, AppEvent::MetadataConsent(Event::Saved(r)));
        })
        .detach()
    }
}
