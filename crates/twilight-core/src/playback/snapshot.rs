use super::*;

#[test]
fn visualization_epoch_tracks_the_playing_occurrence_during_transport_poll() {
    let dir = tempfile::tempdir().unwrap();
    let playback = PlaybackCoordinator::new(
        TwilightDb::open_in_memory().unwrap(),
        None,
        PlaybackWorkspacePersistence::new(
            dir.path().join("session.json"),
            dir.path().join("workspace.json"),
        ),
        &AppSettings::default(),
    )
    .unwrap();
    let entries: Vec<_> = (0..2)
        .map(|_| QueueInsertItem {
            track_id: "same-track".into(),
            snapshot_json: Some(r#"{"source":"same.wav","duration":60}"#.into()),
        })
        .collect();
    let first = playback
        .load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let id = first.window.unwrap().current.unwrap().entry_id;
    let poll = playback.transport_serial.lock();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            assert!(playback.try_shared_snapshot().is_none());
            assert_eq!(playback.try_visualization_epoch(&id), Some(first.clock.epoch));
        });
    });
    drop(poll);
    let second = playback.next(true).unwrap();
    let next = second.window.unwrap().current.unwrap().entry_id;
    assert_eq!(playback.try_visualization_epoch(&id), None);
    assert_eq!(playback.try_visualization_epoch(&next), Some(second.clock.epoch));
    playback.pause().unwrap();
    assert_eq!(playback.try_visualization_epoch(&next), None);
}

impl PlaybackCoordinator {
    /// Reads current coordinator state snapshot.
    pub fn snapshot(&self) -> PlaybackCoordinatorState {
        let _transport = self.transport_serial.lock();
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        self.state_with_window(win)
    }

    /// UI observation skips a pending transport commit instead of blocking the event loop.
    pub fn try_snapshot(&self) -> Option<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.try_lock()?;
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        Some(self.state_with_window(win))
    }

    /// Nonblocking UI read. The clock (including cast state), ICY title and controls
    /// are sampled on every read. Drop the returned Arc after projection so the next
    /// poll can reuse its owned window; a retained snapshot stays immutable.
    pub fn try_shared_snapshot(&self) -> Option<Arc<PlaybackCoordinatorState>> {
        let _transport = self.transport_serial.try_lock()?;
        Some(self.shared_snapshot())
    }

    /// A native poll can hold the transport across IPC. The visualization tap
    /// only needs to verify that the visible occurrence is still playing.
    pub fn try_visualization_epoch(&self, entry_id: &str) -> Option<u64> {
        if self.is_managed_cast() || self.opening.try_lock()?.is_some() {
            return None;
        }
        let queue = self.maintainer.try_lock()?;
        let current = queue.as_ref()?.current_window()?.current.as_ref()?;
        let clock = self.clock.try_lock()?;
        let sample = clock.snapshot();
        (current.entry_id == entry_id
            && current.track_id == sample.track_id
            && sample.state == PlaybackTransportState::Playing)
            .then_some(sample.epoch)
    }

    /// The chosen playback order. Unlike a full snapshot, this never waits for a switch.
    pub fn play_mode(&self) -> PlaybackOrderMode {
        *self.play_mode.read()
    }

    /// The song a switch has already selected but is still opening. The transport stays locked
    /// until the audio is ready, which can take seconds for a stream, so views read this to
    /// show the new song in the meantime.
    pub fn opening_snapshot(&self) -> Option<PlaybackCoordinatorState> {
        self.opening.lock().clone()
    }

    /// Publishes `win` through [`Self::opening_snapshot`] until the returned guard drops.
    /// The queue has already committed this selection; only the audio is outstanding.
    pub(super) fn publish_opening(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        auto_play: bool,
        position: f64,
    ) -> Option<impl Drop + '_> {
        struct Opening<'a>(&'a Mutex<Option<PlaybackCoordinatorState>>);
        impl Drop for Opening<'_> {
            fn drop(&mut self) {
                *self.0.lock() = None;
            }
        }

        let current = win.current.as_ref()?;
        let clock = PlaybackClockSnapshot {
            track_id: current.track_id.clone(),
            position,
            duration: entry_duration_seconds(current),
            state: if auto_play {
                PlaybackTransportState::Playing
            } else {
                PlaybackTransportState::Paused
            },
            ..self.clock.lock().snapshot().clone()
        };
        let gain = *self.gain.lock();
        *self.opening.lock() = Some(PlaybackCoordinatorState {
            window: Some(win.clone()),
            play_mode: mode,
            clock,
            volume: gain.level,
            sleep_fade_gain: gain.fade,
            sleep_timer: self.sleep_timer.lock().state().cloned(),
            stream_title: None,
        });
        Some(Opening(&self.opening))
    }

    // Caller holds transport_serial, so hydration and the clock belong to the same commit.
    pub(super) fn shared_snapshot(&self) -> Arc<PlaybackCoordinatorState> {
        let source = self.maintainer.lock().as_ref().map(|m| m.shared_window());
        let mut cached = self.shared_snapshot.lock();
        if let Some(previous) = cached.as_mut().filter(|p| p.matches(&source)) {
            if let Some(state) = Arc::get_mut(&mut previous.state) {
                *state = self.project_state(state.window.take(), state.stream_title.take());
                return Arc::clone(&previous.state);
            }
            // A companion can read during the same frame as the main window.
            // Don't copy either queue slot when both readers see the same sample.
            let state = &previous.state;
            let gain = *self.gain.lock();
            if state.clock == self.cast_projection(&state.window)
                && state.play_mode == *self.play_mode.read()
                && state.volume == gain.level
                && state.sleep_fade_gain == gain.fade
                && state.sleep_timer.as_ref() == self.sleep_timer.lock().state()
                && state.stream_title.as_deref()
                    == active_stream_title(&state.window, &self.stream_title.lock())
            {
                return Arc::clone(state);
            }
        }
        let state = Arc::new(self.state_with_window(source.as_deref().cloned()));
        *cached = Some(SharedPlaybackSnapshot { source, state: Arc::clone(&state) });
        state
    }

    pub(super) fn state_with_window(&self, window: Option<QueuePlaybackWindow>) -> PlaybackCoordinatorState {
        self.project_state(window, None)
    }

    fn project_state(
        &self,
        window: Option<QueuePlaybackWindow>,
        mut stream_title: Option<String>,
    ) -> PlaybackCoordinatorState {
        let clock=self.cast_projection(&window);
        if let Some(observer) = self.podcast_progress.get() {
            observer.observe(window.as_ref().and_then(|w| w.current.as_ref()), &clock, now_epoch_ms());
        }
        {
            let titles = self.stream_title.lock();
            let title = active_stream_title(&window, &titles);
            if stream_title.as_deref() != title {
                stream_title = title.map(str::to_owned);
            }
        }
        let gain = *self.gain.lock();
        PlaybackCoordinatorState {
            window,
            play_mode: *self.play_mode.read(),
            clock,
            volume: gain.level,
            sleep_fade_gain: gain.fade,
            sleep_timer: self.sleep_timer.lock().state().cloned(),
            stream_title,
        }
    }
}
