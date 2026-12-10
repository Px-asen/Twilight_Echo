//! Observe the active queue occurrence for optional NetEase listening reports.
use super::{TwilightRuntime, ncm_track_id};
use crate::playback::{PlaybackCoordinatorState, PlaybackTransportState};
use serde_json::Value;
use std::sync::Arc;
use twilight_db::{DbResult, TwilightDb, queue::QueueEntryView};
use twilight_plugins::INTERNAL_NCM_PLUGIN_ID;

struct Song {
    occurrence: String,
    track_id: u64,
    title: String,
    artist: String,
    duration_secs: u64,
}

impl Song {
    fn read(
        db: &TwilightDb,
        entry: &QueueEntryView,
        clock_duration: f64,
    ) -> DbResult<Option<Self>> {
        let snapshot: Value = entry
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let Some(track_id) = ncm_track_id::listening(db, entry, &snapshot)? else {
            return Ok(None);
        };
        let row = entry.track.as_ref();
        Ok(Some(Self {
            occurrence: entry.entry_id.clone(),
            track_id,
            title: snapshot["title"]
                .as_str()
                .or_else(|| row.map(|t| t.title.as_str()))
                .unwrap_or("")
                .to_owned(),
            artist: snapshot["artist"]
                .as_str()
                .or_else(|| row.map(|t| t.artist.as_str()))
                .unwrap_or("")
                .to_owned(),
            duration_secs: snapshot["duration"]
                .as_f64()
                .or_else(|| row.map(|t| t.duration))
                .unwrap_or(clock_duration)
                .max(0.0) as u64,
        }))
    }
}

struct ActiveScrobble {
    song: Song,
    account_generation: u64,
    last_pos: f64,
    accrued_secs: f64,
    reported: bool,
}

impl ActiveScrobble {
    async fn report(&mut self, rt: &Arc<TwilightRuntime>) {
        self.reported = true;
        TwilightRuntime::dispatch_scrobble_report(
            rt,
            self.account_generation,
            &self.song.occurrence,
            self.song.track_id,
            &self.song.title,
            &self.song.artist,
            self.accrued_secs.floor() as u64,
            self.song.duration_secs,
        )
        .await;
    }
}

#[derive(Default)]
pub(super) struct Observer {
    active: Option<ActiveScrobble>,
    wake_epoch: Option<u64>,
}

impl Observer {
    pub(super) async fn poll(
        &mut self,
        rt: &Arc<TwilightRuntime>,
        snapshot: impl FnOnce() -> Option<PlaybackCoordinatorState>,
    ) -> DbResult<()> {
        if !rt.app.settings().snapshot().ncm_listening_sync_enabled {
            *self = Self::default();
            return Ok(());
        }
        let Some(state) = snapshot() else {
            return Ok(());
        };
        let entry = state.window.as_ref().and_then(|w| w.current.as_ref());
        // An idle player does not need to keep querying the catalog. Keep the
        // position baseline for an already observed, paused occurrence.
        let ended = state.clock.state == PlaybackTransportState::Ended;
        if state.clock.state != PlaybackTransportState::Playing {
            let Some(a) = &mut self.active else {
                return Ok(());
            };
            if !ended && entry.is_some_and(|e| a.song.occurrence == e.entry_id) {
                a.last_pos = state.clock.position.max(0.0);
                return Ok(());
            }
        }
        let song = entry
            .map(|e| Song::read(rt.app.db(), e, state.clock.duration))
            .transpose()?
            .flatten();
        if self.active.is_none() && song.is_none() {
            return Ok(());
        }
        let pm = &rt.plugin_manager;
        let mut generation = pm.account_generation(INTERNAL_NCM_PLUGIN_ID, "ncm").await;
        if generation.is_none()
            && song.is_some()
            && state.clock.state == PlaybackTransportState::Playing
            && self.wake_epoch != Some(pm.provider_epoch())
        {
            // A bundled provider may be installed but not yet registered (lazy startup).
            // An unavailable plugin is not a reason to retry activation every clock tick.
            if pm
                .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
                .await
                .is_ok()
            {
                generation = pm.account_generation(INTERNAL_NCM_PLUGIN_ID, "ncm").await;
            }
            self.wake_epoch = Some(pm.provider_epoch());
        }
        let Some(generation) = generation else {
            self.active = None;
            return Ok(());
        };
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.account_generation != generation)
        {
            // Time listened under another login cannot be submitted for this one.
            self.active = None;
        }
        let pos = state.clock.position.max(0.0);
        let changed_occurrence = self
            .active
            .as_ref()
            .is_some_and(|a| entry.is_none_or(|e| a.song.occurrence != e.entry_id));
        if !changed_occurrence
            && self
                .active
                .as_ref()
                .is_some_and(|a| song.as_ref().is_none_or(|s| a.song.track_id != s.track_id))
        {
            // Clearing or correcting the local link isn't a playback boundary.
            // Don't flush time for a song the user has just unlinked.
            self.active = None;
        }
        if (changed_occurrence || ended)
            && let Some(mut prev) = self.active.take()
            && !prev.reported
            && prev.accrued_secs >= 10.0
        {
            prev.report(rt).await;
        }
        if ended {
            return Ok(());
        }
        let Some(song) = song else { return Ok(()) };
        let a = self.active.get_or_insert_with(|| ActiveScrobble {
            song,
            account_generation: generation,
            last_pos: pos,
            accrued_secs: 0.0,
            reported: false,
        });
        if state.clock.state == PlaybackTransportState::Playing {
            let delta = pos - a.last_pos;
            if delta > 0.0 && delta <= 5.0 {
                a.accrued_secs += delta;
            }
        }
        a.last_pos = pos;
        if !a.reported
            && a.song.duration_secs > 0
            && a.accrued_secs >= (a.song.duration_secs as f64 * 0.5).clamp(10.0, 240.0)
        {
            a.report(rt).await;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "ncm_listening_tests.rs"]
mod tests;
