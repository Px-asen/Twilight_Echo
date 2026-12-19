use super::native_queue::resolve_entry_source;
use super::*;

impl PlaybackCoordinator {
    fn build_listening_session(
        &self,
        entry: &QueueEntryView,
        now_ms: i64,
        is_playing: bool,
    ) -> ActiveListeningSession {
        if let Some(ref tr) = entry.track {
            let source = if tr.source.trim().is_empty() {
                "local".to_string()
            } else {
                tr.source.clone()
            };
            let cover = tr.cover_ref.clone();
            let cover_source = tr.cover_source.clone().or_else(|| {
                cover.as_ref().map(|_| source.clone())
            });
            let stat_key = if !tr.logical_track_key.trim().is_empty() {
                tr.logical_track_key.clone()
            } else {
                get_logical_track_key(&entry.track_id, &tr.title, &tr.artist)
            };
            let format = tr.codec.trim().to_ascii_uppercase();
            let snapshot_json = serde_json::json!({
                "id": tr.id,
                "title": tr.title,
                "artist": tr.artist,
                "album": tr.album,
                "duration": tr.duration,
                "format": format,
                "source": source,
                "filePath": tr.portable_path,
                "cover": cover,
                "coverSource": cover_source,
            })
            .to_string();
            return ActiveListeningSession {
                bookmark_key: self.bookmarks.listening_key(entry),
                bookmark_live: false,
                entry_id: entry.entry_id.clone(),
                track_id: entry.track_id.clone(),
                stat_key,
                title: tr.title.clone(),
                artist: tr.artist.clone(),
                cover,
                cover_source,
                source,
                snapshot_json: Some(snapshot_json),
                duration_sec: tr.duration.max(0.0),
                last_position_sec: 0.0,
                accumulated_seconds: 0.0,
                total_played_seconds: 0.0,
                last_playing_at_ms: is_playing.then_some(now_ms),
                ever_played: is_playing,
                play_counted: false,
            };
        }

        let snap_val = entry
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let snap_str = |k: &str| -> String {
            snap_val
                .as_ref()
                .and_then(|v| v.get(k))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_string()
        };
        let title = snap_str("title");
        let artist = snap_str("artist");
        let source = {
            let s = snap_str("source");
            if s.is_empty() {
                resolve_entry_source(entry)
            } else {
                s
            }
        };
        let cover = snap_val
            .as_ref()
            .and_then(|v| v.get("cover"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let cover_source = snap_val
            .as_ref()
            .and_then(|v| v.get("coverSource").or_else(|| v.get("cover_source")))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let stat_key = get_logical_track_key(&entry.track_id, &title, &artist);
        ActiveListeningSession {
            bookmark_key: self.bookmarks.listening_key(entry),
            bookmark_live: playback_ab_loop::is_live_stream_entry(entry, entry_duration_seconds(entry)),
            entry_id: entry.entry_id.clone(),
            track_id: entry.track_id.clone(),
            stat_key,
            title,
            artist,
            cover,
            cover_source,
            source,
            snapshot_json: entry.snapshot_json.clone(),
            duration_sec: entry_duration_seconds(entry).max(0.0),
            last_position_sec: 0.0,
            accumulated_seconds: 0.0,
            total_played_seconds: 0.0,
            last_playing_at_ms: is_playing.then_some(now_ms),
            ever_played: is_playing,
            play_counted: false,
        }
    }

    fn live_clock_position_snapshot(&self, now_ms: i64) -> (String, f64, f64) {
        let clock = self.clock.lock();
        let snap = clock.snapshot();
        (snap.track_id.clone(), clock.position_at(now_ms), snap.duration)
    }

    fn apply_clock_position(
        session: &mut ActiveListeningSession,
        clock_track_id: &str,
        live_pos: f64,
        clock_dur: f64,
    ) {
        if clock_track_id == session.track_id {
            if live_pos.is_finite() && live_pos > session.last_position_sec {
                session.last_position_sec = live_pos;
            }
            if session.duration_sec <= 0.0 && clock_dur.is_finite() && clock_dur > 0.0 {
                session.duration_sec = clock_dur;
            }
        }
    }

    pub(super) fn start_listening_session(&self, entry: &QueueEntryView, now_ms: i64, is_playing: bool) {
        let session = self.build_listening_session(entry, now_ms, is_playing);
        *self.listening_tracker.lock() = Some(session);
    }

    pub(super) fn resume_listening_session(&self, entry: &QueueEntryView, now_ms: i64) {
        let mut guard = self.listening_tracker.lock();
        if let Some(session) = guard.as_mut()
            && session.entry_id == entry.entry_id
        {
            if let Some(prev_ms) = session.last_playing_at_ms
                && now_ms > prev_ms
            {
                let delta = ((now_ms - prev_ms) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            session.last_playing_at_ms = Some(now_ms);
            session.ever_played = true;
            return;
        }
        *guard = Some(self.build_listening_session(entry, now_ms, true));
    }

    pub(super) fn pause_listening_session(&self, now_ms: i64) {
        let (clock_track_id, live_pos, clock_dur) = self.live_clock_position_snapshot(now_ms);
        let boundary = self.listening_tracker.lock().as_ref().filter(|s| s.last_playing_at_ms.is_some()).map(|s| (
            s.bookmark_key.clone(), s.track_id.clone(), s.bookmark_live, s.last_position_sec, s.duration_sec));
        if let Some((key,id,live,last,duration)) = boundary {
            let same = clock_track_id == id;
            let _ = self.bookmarks.save_resume_key(&key, &id, if same {live_pos} else {last}, if same && clock_dur > 0. {clock_dur} else {duration}, live, now_ms);
        }
        let payload = {
            let mut guard = self.listening_tracker.lock();
            let Some(session) = guard.as_mut() else {
                return;
            };
            Self::apply_clock_position(session, &clock_track_id, live_pos, clock_dur);
            if let Some(prev) = session.last_playing_at_ms.take() {
                let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            if session.accumulated_seconds >= 0.5 && !session.stat_key.trim().is_empty() {
                let delta_plays = if !session.play_counted && session.total_played_seconds >= 5.0 {
                    session.play_counted = true;
                    1
                } else {
                    0
                };
                let delta_seconds = std::mem::take(&mut session.accumulated_seconds);
                Some((
                    ListeningEventInput {
                        stat_key: session.stat_key.clone(),
                        title: session.title.clone(),
                        artist: session.artist.clone(),
                        day_key: None,
                        delta_seconds,
                        delta_plays,
                        delta_skips: 0,
                        delta_completions: 0,
                        played_at_ms: Some(now_ms),
                        cover: session.cover.clone(),
                        cover_source: session.cover_source.clone(),
                    },
                    session.source.clone(),
                    session.track_id.clone(),
                    session.snapshot_json.clone(),
                ))
            } else {
                None
            }
        };
        if let Some((event, source, track_id, snap)) = payload {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &event,
                &source,
                &track_id,
                snap.as_deref(),
            );
        }
    }

    pub(super) fn flush_listening_progress(&self, now_ms: i64) {
        let clock_snap = self.clock.lock().snapshot().clone();
        if clock_snap.state != PlaybackTransportState::Playing {
            if let Some(session) = self.listening_tracker.lock().as_mut() {
                session.last_playing_at_ms = None;
            }
            return;
        }
        let current = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().and_then(|w| w.current.clone()));
        let payload = {
            let mut guard = self.listening_tracker.lock();
            if let Some(ref cur) = current
                && guard.as_ref().is_none_or(|s| s.entry_id != cur.entry_id)
            {
                *guard = Some(self.build_listening_session(cur, now_ms, true));
            }
            let Some(session) = guard.as_mut() else {
                return;
            };
            if let Some(prev) = session.last_playing_at_ms {
                let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            session.last_playing_at_ms = Some(now_ms);
            session.ever_played = true;
            session.last_position_sec = clock_snap.position.max(0.0);
            if session.duration_sec <= 0.0 && clock_snap.duration > 0.0 {
                session.duration_sec = clock_snap.duration;
            }
            if (session.accumulated_seconds >= 5.0
                || (!session.play_counted
                    && session.total_played_seconds >= 5.0
                    && session.accumulated_seconds >= 0.5))
                && !session.stat_key.trim().is_empty()
            {
                let delta_plays = if !session.play_counted {
                    session.play_counted = true;
                    1
                } else {
                    0
                };
                let delta_seconds = std::mem::take(&mut session.accumulated_seconds);
                Some((
                    ListeningEventInput {
                        stat_key: session.stat_key.clone(),
                        title: session.title.clone(),
                        artist: session.artist.clone(),
                        day_key: None,
                        delta_seconds,
                        delta_plays,
                        delta_skips: 0,
                        delta_completions: 0,
                        played_at_ms: Some(now_ms),
                        cover: session.cover.clone(),
                        cover_source: session.cover_source.clone(),
                    },
                    session.source.clone(),
                    session.track_id.clone(),
                    session.snapshot_json.clone(),
                ))
            } else {
                None
            }
        };
        if let Some((event, source, track_id, snap)) = payload {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &event,
                &source,
                &track_id,
                snap.as_deref(),
            );
        }
    }

    pub(super) fn finish_listening_session(&self, now_ms: i64, natural_end: bool) {
        let (clock_track_id, live_pos, clock_dur) = self.live_clock_position_snapshot(now_ms);
        let Some(mut session) = self.listening_tracker.lock().take() else {
            return;
        };
        if session.ever_played && let Some(observer) = self.podcast_progress.get() {
            let same = clock_track_id == session.track_id;
            observer.finish(&session.track_id, &session.entry_id, session.snapshot_json.as_deref(),
                if same { live_pos } else { session.last_position_sec },
                if same && clock_dur > 0. { clock_dur } else { session.duration_sec }, natural_end, now_ms);
        }
        if !natural_end {
            let same = clock_track_id == session.track_id;
            let _ = self.bookmarks.save_resume_key(&session.bookmark_key, &session.track_id,
                if same {live_pos} else {session.last_position_sec}, if same && clock_dur > 0. {clock_dur} else {session.duration_sec}, session.bookmark_live, now_ms);
        }
        Self::apply_clock_position(&mut session, &clock_track_id, live_pos, clock_dur);
        if let Some(prev) = session.last_playing_at_ms.take() {
            let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
            session.accumulated_seconds += delta;
            session.total_played_seconds += delta;
        }
        if !session.ever_played || session.stat_key.trim().is_empty() {
            return;
        }
        let ratio = if natural_end {
            1.0
        } else if session.duration_sec > 0.0 {
            session.last_position_sec / session.duration_sec
        } else {
            0.0
        };
        let delta_completions = if session.duration_sec > 0.0
            && (natural_end
                || (ratio >= 0.9 && session.total_played_seconds >= session.duration_sec * 0.5))
        {
            1
        } else {
            0
        };
        let delta_skips = if session.duration_sec > 0.0 && ratio < 0.5 && !natural_end {
            1
        } else {
            0
        };
        let delta_seconds = if session.accumulated_seconds >= 0.5 {
            session.accumulated_seconds
        } else {
            0.0
        };
        let delta_plays =
            if !session.play_counted && (delta_completions > 0 || session.total_played_seconds >= 5.0)
            {
                1
            } else {
                0
            };
        if delta_seconds > 0.0 || delta_plays > 0 || delta_skips > 0 || delta_completions > 0 {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &ListeningEventInput {
                    stat_key: session.stat_key,
                    title: session.title,
                    artist: session.artist,
                    day_key: None,
                    delta_seconds,
                    delta_plays,
                    delta_skips,
                    delta_completions,
                    played_at_ms: Some(now_ms),
                    cover: session.cover,
                    cover_source: session.cover_source,
                },
                &session.source,
                &session.track_id,
                session.snapshot_json.as_deref(),
            );
        }
    }

    pub(crate) fn flush_resume_bookmark(&self) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let now = now_epoch_ms();
        let (entry, duration, live) = self.current_entry_with_duration();
        let Some(entry) = entry else { return Ok(()) };
        let clock = self.clock.lock();
        if clock.snapshot().state == PlaybackTransportState::Ended || clock.snapshot().track_id != entry.track_id {return Ok(())}
        let position = clock.position_at(now);
        drop(clock);
        self.bookmarks.save_resume_entry(&entry, position, duration, live, now)
    }

    pub(crate) fn capture_podcast_progress(&self, closing: bool) {
        let _transport = self.transport_serial.lock();
        let Some(observer) = self.podcast_progress.get() else { return };
        let now = now_epoch_ms();
        let state = self.snapshot();
        let mut clock = state.clock;
        if !self.is_managed_cast() {
            clock.position = self.clock.lock().position_at(now);
        }
        observer.observe(state.window.as_ref().and_then(|w| w.current.as_ref()), &clock, now);
        observer.capture(now, closing);
    }
}
