//! Keep metadata work off the 50 ms clock path. Native services still see every
//! control change, including changes that do not advance the queue revision.

use std::{borrow::Cow, time::{Duration, Instant}};

use serde_json::Value;
use twilight_core::{
    AppSettings, CurrentFavorite, PlaybackCoordinatorState, PlaybackOrderMode,
    PlaybackTransportState, twilight_db::{library::TrackRecord, queue::QueueEntryView},
};
use twilight_win32::{
    discord::DiscordActivityData,
    smtc::{SMTC_TIMELINE_EPSILON_SECONDS, SmtcRepeatMode, SmtcUpdate},
    taskbar::ThumbbarState,
    tray::{TrayMenuState, TrayPlayMode},
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct PlaybackPoll {
    idle: Option<(PlaybackTransportState, u64, f64)>,
    last_tick: Option<Instant>,
    entry: Option<QueueEntryView>,
    pub(super) snapshot: Option<Value>,
    stream_title: Option<String>,
    pub(super) tray: TrayMenuState,
    tray_dirty: bool,
    thumbbar: ThumbbarState,
    smtc: MediaSession,
    discord_times: Option<(i64, i64)>,
}

#[derive(Default)]
struct MediaSession {
    cover_checked: Option<(u64, Instant)>,
    cover_uri: String,
    sent: Option<(Controls, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Controls {
    epoch: u64,
    transport: PlaybackTransportState,
    mode: PlaybackOrderMode,
    can_navigate: bool,
    duration: f64,
    rate: f64,
}

pub(super) enum Presence {
    Set(DiscordActivityData),
    Clear,
    Unchanged,
}

impl PlaybackPoll {
    // Only throttle the blocking host call. Platform commands still run every frame.
    pub(super) fn host_tick_due(&mut self, now: Instant) -> bool {
        if self.idle.is_some() && self.last_tick.is_some_and(|last| {
            now.duration_since(last) < Duration::from_millis(200)
        }) {
            return false;
        }
        self.last_tick = Some(now);
        true
    }

    pub(super) fn observe(&mut self, state: &PlaybackCoordinatorState) {
        let entry = state.window.as_ref().and_then(|w| w.current.as_ref());
        let stream_title = state.stream_title.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let changed = self.entry.as_ref() != entry;
        let idle = (state.sleep_timer.is_none() && matches!(state.clock.state,
            PlaybackTransportState::Idle | PlaybackTransportState::Paused | PlaybackTransportState::Ended
        )).then_some((state.clock.state, state.clock.epoch, state.volume));
        if changed || self.idle != idle {
            self.idle = idle;
            self.last_tick = None;
        }
        if !changed && self.stream_title.as_deref() == stream_title {
            return;
        }
        if changed {
            let raw = entry.and_then(|e| e.snapshot_json.as_deref());
            if raw != self.entry.as_ref().and_then(|e| e.snapshot_json.as_deref()) {
                self.snapshot = raw.and_then(|s| serde_json::from_str(s).ok());
            }
            self.entry = entry.cloned();
            self.thumbbar.track_id = entry.map(|e| e.track_id.clone());
            self.tray.track_id = self.thumbbar.track_id.clone();
            self.reset_smtc();
        }
        self.stream_title = stream_title.map(str::to_owned);
        let track = entry.and_then(|e| e.track.as_ref());
        self.tray.track_title = entry.map(|_| {
            stream_title.or_else(|| track.map(|t| t.title.as_str()))
                .unwrap_or_else(|| self.text("title")).to_owned()
        });
        self.tray.track_artist = entry.map(|_| {
            track.map(|t| t.artist.as_str()).unwrap_or_else(|| self.text("artist")).to_owned()
        });
        self.tray_dirty = true;
        self.smtc.sent = None;
        // Retain active presence until a pause/empty queue has actually cleared it.
        if entry.is_some() && state.clock.state == PlaybackTransportState::Playing {
            self.reset_discord();
        }
    }

    fn text(&self, key: &str) -> &str {
        self.snapshot.as_ref().and_then(|v| v.get(key)).and_then(Value::as_str).unwrap_or("")
    }

    // Audit runs after command processing and can see a newer snapshot than observe().
    pub(super) fn audit_snapshot(&self, entry: &QueueEntryView) -> Option<Cow<'_, Value>> {
        let raw = entry.snapshot_json.as_deref()?;
        if self.entry.as_ref().and_then(|e| e.snapshot_json.as_deref()) == Some(raw) {
            self.snapshot.as_ref().map(Cow::Borrowed)
        } else {
            serde_json::from_str(raw).ok().map(Cow::Owned)
        }
    }

    pub(super) fn track(&self) -> Option<&TrackRecord> {
        self.entry.as_ref()?.track.as_ref()
    }

    fn album(&self) -> &str {
        self.track().map(|t| t.album.as_str()).unwrap_or_else(|| self.text("album"))
    }

    pub(super) fn reset_smtc(&mut self) {
        self.smtc = MediaSession::default();
    }

    pub(super) fn publish_smtc(
        &mut self,
        state: &PlaybackCoordinatorState,
        enabled: bool,
        artwork_revision: u64,
        now: Instant,
        resolve: impl FnOnce(Option<&TrackRecord>, Option<&Value>) -> Option<String>,
        send: impl FnOnce(SmtcUpdate) -> bool,
    ) {
        if !enabled {
            self.reset_smtc();
            return;
        }
        let has_track = self.entry.is_some();
        // Broker notifications cover remote completions. Local files can appear
        // without a notification, including while paused or showing a fallback.
        if has_track && self.smtc.cover_checked.is_none_or(|(revision, at)| {
            revision != artwork_revision || now.duration_since(at) >= Duration::from_secs(1)
        }) {
            let cover = resolve(self.track(), self.snapshot.as_ref()).unwrap_or_default();
            self.smtc.cover_checked = Some((artwork_revision, now));
            if cover != self.smtc.cover_uri {
                self.smtc.cover_uri = cover;
                self.smtc.sent = None;
            }
        }
        let clock = &state.clock;
        let controls = Controls {
            epoch: clock.epoch,
            transport: clock.state,
            mode: state.play_mode,
            can_navigate: has_track && state.window.as_ref().is_some_and(|w| w.queue.total > 1),
            duration: clock.duration,
            rate: clock.rate,
        };
        if let Some((previous, position)) = self.smtc.sent
            && previous == controls
            && (!has_track || clock.duration <= 0.
                || (position - clock.position).abs() < SMTC_TIMELINE_EPSILON_SECONDS)
        {
            return;
        }
        let track = self.track();
        let sent = send(SmtcUpdate {
            enabled,
            has_track,
            is_playing: clock.state == PlaybackTransportState::Playing,
            is_loading: clock.state == PlaybackTransportState::Loading,
            can_next: controls.can_navigate,
            can_previous: controls.can_navigate,
            shuffle: state.play_mode == PlaybackOrderMode::Shuffle,
            auto_repeat_mode: match state.play_mode {
                PlaybackOrderMode::Repeat => SmtcRepeatMode::Track,
                PlaybackOrderMode::ListLoop => SmtcRepeatMode::List,
                _ => SmtcRepeatMode::None,
            },
            position_seconds: clock.position,
            duration_seconds: clock.duration,
            playback_rate: clock.rate,
            title: self.tray.track_title.clone().unwrap_or_default(),
            artist: self.tray.track_artist.clone().unwrap_or_default(),
            album: self.album().to_owned(),
            album_artist: track.map(|t| t.album_artist.clone()).unwrap_or_default(),
            track_number: track.and_then(|t| t.track_number).unwrap_or(0).max(0) as u32,
            cover_uri: self.smtc.cover_uri.clone(),
        });
        self.smtc.sent = sent.then_some((controls, clock.position));
    }

    pub(super) fn thumbbar(
        &mut self,
        enabled: bool,
        playing: bool,
        favorite: &CurrentFavorite,
        dark: bool,
    ) -> &ThumbbarState {
        let bar = &mut self.thumbbar;
        bar.locale = twilight_win32::locale::active_locale();
        bar.enabled = enabled;
        bar.is_playing = playing;
        bar.favorite_available = favorite.available;
        bar.favorite_liked = favorite.liked;
        bar.favorite_loading = favorite.loading;
        bar.dark_system_ui = dark;
        bar
    }

    pub(super) fn publish_tray(
        &mut self,
        state: &PlaybackCoordinatorState,
        settings: &AppSettings,
        favorite: &CurrentFavorite,
        afterglow: bool,
        accelerator: &str,
        send: impl FnOnce(TrayMenuState) -> bool,
    ) {
        let tray = &mut self.tray;
        let locale = twilight_win32::locale::active_locale();
        let playing = state.clock.state == PlaybackTransportState::Playing;
        let mode = match state.play_mode {
            PlaybackOrderMode::Sequential => TrayPlayMode::Sequential,
            PlaybackOrderMode::ListLoop => TrayPlayMode::ListLoop,
            PlaybackOrderMode::Repeat => TrayPlayMode::Repeat,
            PlaybackOrderMode::Shuffle => TrayPlayMode::Shuffle,
            PlaybackOrderMode::Heart => TrayPlayMode::Heart,
        };
        let lyrics = settings.desktop_lyrics.as_ref();
        let enabled = lyrics.is_some_and(|s| s["enabled"] == true);
        let locked = lyrics.is_some_and(|s| s["locked"] == true);
        if !self.tray_dirty && tray.locale == locale && tray.is_playing == playing && tray.play_mode == mode
            && tray.favorite_available == favorite.available && tray.favorite_liked == favorite.liked
            && tray.favorite_loading == favorite.loading && tray.desktop_lyrics_enabled == enabled
            && tray.desktop_lyrics_locked == locked && tray.afterglow_active == afterglow
            && tray.afterglow_restore_accelerator == accelerator
        {
            return;
        }
        tray.locale = locale;
        tray.is_playing = playing;
        tray.play_mode = mode;
        tray.favorite_available = favorite.available;
        tray.favorite_liked = favorite.liked;
        tray.favorite_loading = favorite.loading;
        tray.desktop_lyrics_enabled = enabled;
        tray.desktop_lyrics_locked = locked;
        tray.afterglow_active = afterglow;
        accelerator.clone_into(&mut tray.afterglow_restore_accelerator);
        self.tray_dirty = !send(tray.clone());
    }

    pub(super) fn reset_discord(&mut self) {
        self.discord_times = None;
    }

    pub(super) fn presence(&mut self, state: &PlaybackCoordinatorState, now_ms: i64) -> Presence {
        let clock = &state.clock;
        if self.entry.is_none() || clock.state != PlaybackTransportState::Playing {
            return if self.discord_times.take().is_some() { Presence::Clear } else { Presence::Unchanged };
        }
        let (start_ms, duration_ms, end_ms) = super::discord_times(clock.position, clock.duration, now_ms);
        let start = start_ms / 1000;
        if self.discord_times.is_some_and(|(prev, duration)| {
            (prev - start).abs() < 2 && duration == duration_ms
        }) {
            return Presence::Unchanged;
        }
        self.discord_times = Some((start, duration_ms));
        Presence::Set(super::discord_activity(
            self.tray.track_title.as_deref().unwrap_or_default(),
            self.tray.track_artist.as_deref().unwrap_or_default(),
            Some(self.album()), start_ms, end_ms,
        ))
    }
}
