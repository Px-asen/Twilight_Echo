//! One serial writer for the drawer. Only the request's fields are patched on the current rack.
use super::*;
use std::collections::VecDeque;
use twilight_shell::hifi_dsp::{Action, Deck};
#[path = "dsp_deck_controller/edits.rs"]
mod edits;
#[cfg(test)]
#[path = "dsp_deck_controller/tests.rs"]
mod tests;
#[derive(Default)]
pub(super) struct Controller {
    pending: VecDeque<Action>,
    flight: Option<Action>,
    error: String,
}
impl Controller {
    fn push(&mut self, a: Action) {
        if self.pending.back().is_some_and(|p| a.replaces(p)) {
            self.pending.pop_back();
        }
        self.pending.push_back(a);
    }
}
/// Captured with the rendered controls, including when dispatch is deferred to the event pump.
#[derive(Clone, Debug)]
pub struct ToolsSelection {
    ab_revision: u64,
    ab_occurrence: String,
    bookmark: twilight_core::playback::BookmarkSelection,
}
impl TwilightDesktopApp {
    pub(super) fn sync_hifi_tools_bridge(&mut self, cx: &mut Context<Self>) {
        use twilight_shell::player_bar::{HifiToolsAction, HifiToolsBridge};

        let mut bridge = HifiToolsBridge::default();
        if let Some(rt) = &self.runtime {
            let pb = rt.app().playback();
            let Some((ab_loop, bookmarks)) = pb.try_tools_state() else {
                // A switch holds the transport until its audio opens; waiting here would freeze
                // the window. The next pass binds the new song. Until then, don't draw the
                // previous song's loop range or offer its bookmarks.
                let shown = self.projected_entry.as_ref().map(|e| &e.entry_id);
                if cx.try_global::<HifiToolsBridge>().is_some_and(|b| b.ab_loop.occurrence_id.as_ref() != shown) {
                    cx.set_global(bridge);
                }
                return;
            };
            bridge.ab_loop = ab_loop;
            if let Ok(bm) = bookmarks {
                bridge.bookmarks = bm;
            }
            if let Some(snap) = pb.try_shared_snapshot() {
                bridge.duration_sec = snap.clock.duration;
                bridge.position_sec = snap.clock.position;
            }
        } else {
            let pb = &self.shell.read(cx).model.playback;
            bridge.duration_sec = pb.duration_sec;
            bridge.position_sec = pb.position_sec;
        }
        let weak = cx.weak_entity();
        let eq = self.event_queue.clone();
        let shown = ToolsSelection {
            ab_revision: bridge.ab_loop.revision,
            ab_occurrence: bridge.ab_loop.occurrence_id.clone().unwrap_or_default(),
            bookmark: (&bridge.bookmarks).into(),
        };
        bridge.on_action = Some(std::sync::Arc::new(
            move |action: HifiToolsAction, cx: &mut gpui::App| {
                let dispatched = weak
                    .update(cx, |app, cx| app.handle_hifi_tools_action(&shown,action.clone(), cx))
                    .is_ok();
                if !dispatched {
                    push_event(&eq, AppEvent::DspDomainEvent(super::dsp_workspace_controller::Event::HifiTools(shown.clone(), action)));
                }
            },
        ));
        let changed = cx.try_global::<HifiToolsBridge>().is_none_or(|old| {
            old.ab_loop != bridge.ab_loop || old.bookmarks != bridge.bookmarks
        });
        cx.set_global(bridge);
        if changed { self.shell.update(cx, |_, cx| cx.notify()); }
    }

    pub(super) fn handle_hifi_tools_action(
        &mut self,
        shown: &ToolsSelection,
        action: twilight_shell::player_bar::HifiToolsAction,
        cx: &mut Context<Self>,
    ) {
        use twilight_shell::player_bar::HifiToolsAction;

        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let pb = rt.app().playback();
        use twilight_core::playback::BookmarkCommand as B;
        use HifiToolsAction as A;
        let rev = shown.ab_revision;
        let occ = shown.ab_occurrence.as_str();
        let bookmark = |cmd| pb.apply_bookmark_command(&shown.bookmark, cmd);
        let range_edit = matches!(action, A::SetAbLoopA | A::SetAbLoopB | A::ToggleAbLoop | A::ClearAbLoop);
        let result = match action {
            A::SetAbLoopA => pb.set_ab_loop_a(rev,occ,None).map(|_| None),
            A::SetAbLoopB => pb.set_ab_loop_b(rev,occ,None).map(|_| None),
            A::ToggleAbLoop => pb.toggle_ab_loop(rev,occ,None).map(|_| None),
            A::ClearAbLoop => pb.clear_ab_loop(Some(rev),Some(occ)).map(|_| None),
            A::AddBookmark(label) => bookmark(B::Add(label)),
            A::RenameBookmark {id,label} => bookmark(B::Rename(id,label)),
            A::RemoveBookmark(id) => bookmark(B::Remove(id)),
            A::JumpBookmark(id) => bookmark(B::Seek(id)),
            A::AcceptResumeOffer => bookmark(B::AcceptResume),
            A::DismissResumeOffer => bookmark(B::DismissResume),
        };

        match result {
            Ok(Some(state)) => self.project_playback(&rt, &state, cx),
            Ok(None) => {}
            Err(twilight_core::CoreError::Conflict(message)) => {
                // A stale control is not an engine failure. Rebinding below makes the next
                // intentional click safe; retrying the old action on another song would not.
                if !range_edit || pb.ab_loop_state().error.is_none() {
                    let msg=message.strip_prefix("STALE_REVISION: ").unwrap_or(&message);
                    self.push_global_notice(twilight_ui::overlays::GlobalNoticeRequest::new(
                        twilight_ui::overlays::ToastKind::Info, msg.to_owned(),
                    ).dedupe_key("hifi-tools-selection").sticky(false).duration_ms(3200),cx);
                }
            }
            Err(err) => self.report_error(err.to_string(),cx),
        }
        self.sync_hifi_tools_bridge(cx);
        self.shell.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn sync_dsp_deck(&mut self, cx: &mut Context<Self>) {
        let m = &self.shell.read(cx).model;
        let tools_open = m.hifi.open && m.hifi.active_tab == twilight_shell::view_model::HifiPanelTab::Tools;
        let rebind = cx.try_global::<twilight_shell::player_bar::HifiToolsBridge>().is_none_or(|bridge| {
            bridge.bookmarks.occurrence_id != m.queue.selected_entry_id
                || bridge.bookmarks.resume_offer.is_some()
                || self.runtime.as_ref().is_some_and(|rt| {
                    bridge.bookmarks.revision != rt.app().playback().bookmarks_revision()
                        || bridge.ab_loop.revision != rt.app().playback().ab_loop_revision()
                })
        });
        if tools_open || rebind { self.sync_hifi_tools_bridge(cx); }
        let h = &self.shell.read(cx).model.hifi;
        if !h.open || h.active_tab != twilight_shell::view_model::HifiPanelTab::Dsp {
            return;
        }
        let mut d = if let Some(n) = self
            .runtime
            .as_ref()
            .and_then(|r| r.app().playback().native())
        {
            let Some(r) = n.dsp.try_rack_state() else {
                return;
            };
            Deck::project(&r)
        } else {
            Deck {
                error: "音频引擎不可用".into(),
                ..Default::default()
            }
        };
        if !self.dsp_deck.error.is_empty() {
            d.error.clone_from(&self.dsp_deck.error)
        }
        d.pending = self.dsp_deck.flight.is_some();
        for a in self.dsp_deck.flight.iter().chain(&self.dsp_deck.pending) {
            d.preview(a)
        }
        if d.mode == twilight_core::tae::ReplayGainMode::Loudnorm
            && let Some(rt) = &self.runtime
        {
            d.loudnorm = rt.app().playback().loudnorm_status().to_string();
        }
        if h.dsp != d {
            self.shell.update(cx, |s, cx| {
                s.model.hifi.dsp = d;
                cx.notify()
            });
        }
    }
    pub(super) fn dsp_deck_action(&mut self, a: Action, cx: &mut Context<Self>) {
        if matches!(a, Action::ChooseIr) {
            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("选择脉冲响应 (WAV / FLAC / AIFF)".into()),
            });
            cx.spawn(async move |weak, cx| {
                let picked = picker.await;
                let _ = weak.update(cx, |s, cx| match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(p) = paths.first() {
                            s.dsp_deck_action(Action::SetIr(p.to_string_lossy().into_owned()), cx)
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => {
                        s.dsp_deck.error = e.to_string();
                        s.sync_dsp_deck(cx);
                    }
                    Err(e) => {
                        s.dsp_deck.error = e.to_string();
                        s.sync_dsp_deck(cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.dsp_deck.error.clear();
        self.dsp_deck.push(a.clone());
        self.shell.update(cx, |s, cx| {
            s.model.hifi.dsp.preview(&a);
            s.model.hifi.dsp.pending = true;
            s.model.hifi.dsp.error.clear();
            cx.notify()
        });
        self.start_dsp_transaction(cx)
    }
    fn start_dsp_transaction(&mut self, cx: &mut Context<Self>) {
        if self.dsp_deck.flight.is_some() {
            return;
        }
        let Some(a) = self.dsp_deck.pending.pop_front() else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            self.dsp_deck.error = "音频引擎不可用".into();
            self.sync_dsp_deck(cx);
            return;
        };
        self.dsp_deck.flight = Some(a.clone());
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || apply(rt.app(), &a))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);
            push_event(&q, AppEvent::DspDeckSaved(result))
        })
        .detach();
    }
    pub(super) fn dsp_deck_saved(&mut self, r: Result<(), String>, cx: &mut Context<Self>) {
        self.dsp_deck.flight = None;
        if let Err(e) = r {
            self.dsp_deck.error = e
        }
        self.start_dsp_transaction(cx);
        self.sync_dsp_deck(cx);
        self.last_telemetry_poll = Instant::now() - Duration::from_millis(501);
    }
}
fn apply(app: &twilight_core::AppCore, a: &Action) -> Result<(), String> {
    let n = app.playback().native().ok_or("音频引擎不可用")?;
    if let Action::SetIr(s) = a
        && !s.is_empty()
    {
        let p = std::path::Path::new(s);
        if !p.is_file()
            || !p.extension().is_some_and(|e| {
                ["wav", "flac", "aif", "aiff"]
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(x))
            })
        {
            return Err("请选择可读取的 WAV、FLAC 或 AIFF 脉冲响应".into());
        }
        let meta = n
            .engine
            .metadata(s)
            .map_err(|e| format!("无法读取 IR：{e}"))?;
        if meta.sample_rate == 0 || meta.channels == 0 {
            return Err("IR 没有可解码的音轨".into());
        }
    }
    let base = n.dsp.rack_state();
    let mut next = base.clone();
    edits::edit(&mut next, a)?;
    if base == next {
        return Ok(());
    }
    app.save_dsp_rack(&base, next)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
