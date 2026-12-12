//! A surviving companion must not keep the last song after the main view is unloaded.
use super::*;
use twilight_windows::desktop_lyrics::{
    DesktopLyricsSession, DesktopLyricsStatus, DesktopLyricsTrackSummary,
};

#[derive(Default)]
pub(super) struct Pending {
    generation: u64,
    occurrence: Option<String>,
    initialized: bool,
    task: Option<gpui::Task<Result<(), tokio::task::JoinError>>>,
}
impl Pending {
    pub fn cancel(&mut self) {
        if !self.initialized {
            return;
        }
        self.task.take();
        self.generation = self.generation.wrapping_add(1);
        self.occurrence = None;
        self.initialized = false;
    }
    fn changed(&mut self, occurrence: Option<&str>) -> Option<u64> {
        if self.initialized && self.occurrence.as_deref() == occurrence {
            return None;
        }
        self.task.take();
        self.generation = self.generation.wrapping_add(1);
        self.occurrence = occurrence.map(str::to_owned);
        self.initialized = true;
        Some(self.generation)
    }
    fn accepts(&self, generation: u64, occurrence: &str, current: Option<&str>) -> bool {
        self.initialized
            && generation == self.generation
            && self.occurrence.as_deref() == Some(occurrence)
            && current == Some(occurrence)
    }
}

impl DesktopSession {
    pub(super) fn sync_detached_lyrics(
        &mut self,
        runtime: &Arc<TwilightRuntime>,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.companions.lyrics.filter(|h| h.entity(cx).is_ok()) else {
            self.detached_lyrics.cancel();
            return;
        };
        let Some(state) = runtime.app().playback().try_shared_snapshot() else {
            return;
        };
        let entry = state.window.as_ref().and_then(|w| w.current.as_ref());
        let Some(token) = self
            .detached_lyrics
            .changed(entry.map(|e| e.entry_id.as_str()))
        else {
            return;
        };
        let mut session = DesktopLyricsSession {
            session_id: format!("detached:{token}"),
            content_revision: token,
            status: if entry.is_some() {
                DesktopLyricsStatus::Loading
            } else {
                DesktopLyricsStatus::Idle
            },
            ..Default::default()
        };
        if let Some(entry) = entry {
            let summary = crate::app_controller::window_integrations_controller::mini_snapshot_from_state(
                runtime,
                &state,
                crate::app_controller::now_epoch_ms().max(0) as u64,
            ).track;
            session.track = Some(DesktopLyricsTrackSummary {
                id: entry.track_id.clone(),
                title: summary
                    .as_ref()
                    .map(|s| s.title.clone())
                    .unwrap_or_default(),
                artist: summary
                    .as_ref()
                    .map(|s| s.artist.clone())
                    .unwrap_or_default(),
            });
        }
        let _ = handle.update(cx, |view, _, cx| {
            view.set_session(session);
            cx.notify();
        });
        let Some(entry) = entry.cloned() else {
            return;
        };
        let runtime = runtime.clone();
        let context = self.context.clone();
        self.detached_lyrics.task = Some(gpui_tokio::Tokio::spawn(cx, async move {
            for attempt in 0..=crate::playing_lyrics::RETRY_MS.len() {
                if attempt > 0 {
                    tokio::time::sleep(Duration::from_millis(
                        crate::playing_lyrics::RETRY_MS[attempt - 1],
                    ))
                    .await;
                }
                let result = runtime
                    .resolve_playing_occurrence(entry.clone())
                    .await
                    .map(Box::new);
                let retry = result.as_ref().is_ok_and(|s| s.failed_source.is_some());
                context.send(SessionCommand::DetachedLyrics {
                    token,
                    occurrence: entry.entry_id.clone(),
                    result,
                });
                if !retry {
                    break;
                }
            }
        }));
    }

    pub(super) fn accept_detached_lyrics(
        &mut self,
        token: u64,
        occurrence: &str,
        result: Result<Box<twilight_core::ResolvedTrackLyricsSession>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.main.is_some() {
            return;
        }
        let Some(runtime) = &self.context.runtime else {
            return;
        };
        let Some(state) = runtime.app().playback().try_snapshot() else {
            if self.detached_lyrics.accepts(token, occurrence, Some(occurrence)) {
                self.context.send(SessionCommand::DetachedLyrics {
                    token,
                    occurrence: occurrence.to_owned(),
                    result,
                });
            }
            return;
        };
        let current = state.window.as_ref().and_then(|w| w.current.as_ref());
        if !self
            .detached_lyrics
            .accepts(token, occurrence, current.map(|e| e.entry_id.as_str()))
        {
            return;
        }
        let Some(handle) = self.companions.lyrics else {
            return;
        };
        let _ = handle.update(cx, |view, _, cx| {
            let mut session = view.session.clone();
            match result {
                Ok(resolved) => {
                    session.status = if !resolved.lines.is_empty() {
                        DesktopLyricsStatus::Ready
                    } else if resolved.failed_source.is_some() {
                        DesktopLyricsStatus::Error
                    } else {
                        DesktopLyricsStatus::Empty
                    };
                    session.lyric_offset_ms =
                        (resolved.effective_offset_seconds * 1000.).round() as i64;
                    session.lines = resolved
                        .lines
                        .iter()
                        .enumerate()
                        .map(crate::playing_lyrics::project_desktop_line)
                        .collect();
                }
                Err(_) => {
                    session.status = DesktopLyricsStatus::Error;
                    session.lines.clear();
                }
            }
            view.set_session(session);
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detached_lyrics_reject_reordered_occurrences_and_previous_window_read() {
        let mut p = Pending::default();
        let a = p.changed(Some("same-track-first")).unwrap();
        assert!(p.changed(Some("same-track-first")).is_none());
        let b = p.changed(Some("same-track-second")).unwrap();
        assert!(!p.accepts(a, "same-track-first", Some("same-track-first")));
        assert!(!p.accepts(b, "same-track-second", Some("same-track-first")));
        assert!(p.accepts(b, "same-track-second", Some("same-track-second")));
        p.cancel();
        assert!(!p.accepts(b, "same-track-second", Some("same-track-second")));
        assert!(p.changed(Some("same-track-second")).unwrap() > b);
        p.changed(None);
        assert!(p.occurrence.is_none());
    }
}
