use super::*;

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
