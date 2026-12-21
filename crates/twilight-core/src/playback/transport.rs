use super::*;

impl PlaybackCoordinator {
    /// Starts or resumes playback on the bound active track.
    pub fn play(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Play)?{return Ok(s)}
        self.ensure_audio_recovered()?;
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let clock = self.clock.lock().snapshot().clone();
            let pos = if matches!(
                clock.state,
                PlaybackTransportState::Ended | PlaybackTransportState::Idle
            ) {
                0.0
            } else {
                clock.position
            };
            let sync_result = if let Some(stack) = self.native.get() {
                if self.native_window.lock().is_none()
                    || stack.engine.generation()
                        != self.last_engine_generation.load(Ordering::Acquire)
                {
                    self.sync_native_window(w, *self.play_mode.read(), true, pos)
                } else {
                    let src = self.native_record_item(cur).source;
                    let res = self.provider_slots.with_open_error(&src, || stack.engine.play(&src, pos));
                    if res.is_ok() {
                        self.reapply_active_ab_loop(stack);
                    }
                    res
                }
            } else {
                Ok(())
            };
            if let Err(err) = sync_result {
                if matches!(
                    self.clock.lock().snapshot().state,
                    PlaybackTransportState::Playing | PlaybackTransportState::Loading
                ) {
                    let err_now = now_epoch_ms();
                    self.pause_listening_session(err_now);
                    self.clock
                        .lock()
                        .set_transport(PlaybackTransportState::Paused, None, err_now);
                }
                return Err(self.provider_slots.legacy_failure(cur).unwrap_or(err));
            }
            if matches!(
                clock.state,
                PlaybackTransportState::Ended | PlaybackTransportState::Idle
            ) {
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: cur.track_id.clone(),
                        position: pos,
                        duration: Some(entry_duration_seconds(cur)),
                        rate: Some(clock.rate),
                        state: Some(PlaybackTransportState::Playing),
                    },
                    now,
                );
                if let Some(cursor) = self.native_window.lock().as_mut() {
                    cursor.terminal_boundary = false;
                }
            } else {
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Playing, None, now);
            }
            if self.unconfirmed_radio_queue.lock().as_deref()==Some(w.queue.id.as_str()) {
                self.unconfirmed_radio_queue.lock().take();
                self.save_playback_session(*self.resume_mode.read())?;
            }
            self.record_played_entry(cur, *self.play_mode.read(), now);
            self.resume_listening_session(cur, now);
        }
        Ok(self.state_with_window(win))
    }

    /// Pauses active playback keeping the current playhead anchored.
    pub fn pause(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Pause)?{return Ok(s)}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        if let Some(stack) = self.native.get() {
            stack.engine.pause()?;
        }
        self.clock
            .lock()
            .set_transport(PlaybackTransportState::Paused, None, now);
        self.pause_listening_session(now);
        Ok(self.snapshot())
    }

    /// Cast keeps the selected occurrence's timeline while silencing native output.
    pub(crate) fn stop_local_for_cast(&self,occurrence:&str)->CoreResult<f64>{
        let locale = self.resolved_locale();
        let _transport=self.transport_serial.lock();
        let now=now_epoch_ms();self.poll_native(now)?;
        if self.snapshot().window.and_then(|w|w.current).is_none_or(|e|e.entry_id!=occurrence){
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "投送前播放项目已变化",
                    "Playback item changed before casting",
                )
                .into(),
            ));
        }
        let pos=self.clock.lock().position_at(now);
        self.stop_output_test();self.pause_listening_session(now);self.reset_ab_loop_for_entry(None,None);
        self.automix.invalidate(self.native.get(),"cast");
        if let Some(s)=self.native.get(){
            s.engine.stop()?;
            if s.engine.playback_info()?.state!=tae::types::PlaybackState::Stopped{
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "本机播放引擎尚未确认停止",
                        "Local playback engine has not confirmed stop yet",
                    )
                    .into(),
                ));
            }
        }
        self.clock.lock().set_transport(PlaybackTransportState::Paused,None,now);Ok(pos)
    }

    /// Stops playback and resets the clock to `0.0s` `Idle`.
    pub fn stop(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::End)?{return Ok(s)}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        self.reset_ab_loop_for_entry(None, None);
        self.automix.invalidate(self.native.get(), "stopped");
        if let Some(stack) = self.native.get() {
            stack.engine.stop()?;
        }
        if let Some(cursor) = self.native_window.lock().as_mut() {
            cursor.terminal_boundary = false;
        }
        self.clock.lock().reset(now);
        *self.last_played_entry.lock() = None;
        *self.stream_title.lock() = None;
        if !self
            .sleep_timer
            .lock()
            .state()
            .is_some_and(|s| s.desktop_stop && s.active)
        {
            self.sleep_timer.lock().cancel();
        }
        self.apply_sleep_fade_gain(1.0)?;
        Ok(self.snapshot())
    }

    fn demote_active_transport_to_paused(&self) {
        if matches!(
            self.clock.lock().snapshot().state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            let err_now = now_epoch_ms();
            self.pause_listening_session(err_now);
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Paused, None, err_now);
        }
    }

    /// Seeks to `position_sec` within the current track.
    pub fn seek(&self, position_sec: f64) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Seek(position_sec))?{return Ok(s)}
        self.seek_internal(position_sec, false)
    }

    /// A displayed lyric/timeline may outlive its queue occurrence.
    pub fn seek_occurrence(&self,entry_id:&str,position_sec:f64)->CoreResult<PlaybackCoordinatorState> {
        self.seek_occurrence_if_current(entry_id, position_sec)?.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "播放项目已变化",
                    "Playback item has changed",
                )
                .into(),
            )
        })
    }

    /// Seek from a desktop gesture. If playback advanced while the gesture was queued,
    /// skip it rather than applying it to the next occurrence of the same track.
    pub fn seek_occurrence_if_current(
        &self,
        entry_id: &str,
        position_sec: f64,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let matches = self.maintainer.lock().as_ref()
            .and_then(|maintainer| maintainer.current_window())
            .and_then(|window| window.current.as_ref())
            .is_some_and(|entry| entry.entry_id == entry_id);
        if !matches {
            return Ok(None);
        }
        if self.is_managed_cast() {
            drop(transport);
            return self.seek_on_receiver(entry_id, position_sec).map(Some);
        }
        self.seek_internal(position_sec, false).map(Some)
    }

    pub(super) fn seek_internal(
        &self,
        position_sec: f64,
        auto_play_restart: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let target_pos = position_sec.max(0.0);
        self.automix.invalidate(self.native.get(), "seek");
        let clock_state = self.clock.lock().snapshot().state;
        let is_active_transport = matches!(
            clock_state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        );
        let should_play = is_active_transport || auto_play_restart;
        let mut next_state = None;
        let mut started_from_inactive = false;
        let mut synced_window = false;

        if let Some(stack) = self.native.get() {
            let needs_window_resync = self.native_window.lock().is_none()
                || stack.engine.generation()
                    != self.last_engine_generation.load(Ordering::Acquire);
            if needs_window_resync {
                if should_play {
                    let win = self
                        .maintainer
                        .lock()
                        .as_ref()
                        .and_then(|m| m.current_window().cloned());
                    if let Some(ref w) = win
                        && w.current.is_some()
                    {
                        if let Err(err) =
                            self.sync_native_window(w, *self.play_mode.read(), true, target_pos)
                        {
                            self.demote_active_transport_to_paused();
                            return Err(err);
                        }
                        synced_window = true;
                        next_state = Some(PlaybackTransportState::Playing);
                        started_from_inactive = !is_active_transport;
                    } else if is_active_transport {
                        self.demote_active_transport_to_paused();
                    }
                }
            } else if auto_play_restart && !is_active_transport {
                let win = self
                    .maintainer
                    .lock()
                    .as_ref()
                    .and_then(|m| m.current_window().cloned());
                if let Some(ref w) = win
                    && let Some(ref cur) = w.current
                {
                    let src = self.native_record_item(cur).source;
                    if let Err(err) = self.provider_slots.with_open_error(&src, || stack.engine.play(&src, target_pos)) {
                        self.demote_active_transport_to_paused();
                        return Err(err);
                    }
                    self.reapply_active_ab_loop(stack);
                    if let Some(cursor) = self.native_window.lock().as_mut() {
                        cursor.terminal_boundary = false;
                    }
                    next_state = Some(PlaybackTransportState::Playing);
                    started_from_inactive = true;
                }
            } else if let Err(err) = stack.engine.seek(target_pos) {
                self.demote_active_transport_to_paused();
                return Err(err.into());
            } else {
                self.reapply_active_ab_loop(stack);
            }
        } else if auto_play_restart && !is_active_transport {
            next_state = Some(PlaybackTransportState::Playing);
            started_from_inactive = true;
        }

        let now = now_epoch_ms();
        self.clock.lock().seek(target_pos, next_state, now);
        if started_from_inactive
            && let Some(cur) = self
                .maintainer
                .lock()
                .as_ref()
                .and_then(|m| m.current_window())
                .and_then(|w| w.current.clone())
        {
            if !synced_window {
                self.record_played_entry(&cur, *self.play_mode.read(), now);
            }
            self.resume_listening_session(&cur, now);
        }
        if let Some(session) = self.listening_tracker.lock().as_mut() {
            session.last_position_sec = target_pos;
        }
        Ok(self.snapshot())
    }

    /// Jumps to the next entry in the SQLite queue and rebinds the 2-slot native window.
    pub fn next(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Next(auto_play))?{return Ok(s)}
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        self.step_queue(1, auto_play)
    }

    /// Jumps to the previous entry OR restarts the current track if elapsed > `3.0s` and
    /// `PreviousButtonAction::Restart` is active.
    pub fn previous(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Previous(auto_play))?{return Ok(s)}
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        let cur_pos = self.clock.lock().position_at(now);
        if *self.previous_action.read() == PreviousButtonAction::Restart
            && cur_pos > PREVIOUS_RESTART_THRESHOLD_SECONDS
        {
            return self.seek_internal(0.0, auto_play);
        }
        self.step_queue(-1, auto_play)
    }

    /// Handles natural EOF transition via `LibraryNativeQueueMaintainer` and sleep timer boundary.
    pub fn on_track_ended(&self) -> CoreResult<(PlaybackCoordinatorState, bool)> {
        self.ensure_audio_recovered()?;
        let _transport = self.transport_serial.lock();
        let now = now_epoch_ms();
        self.finish_listening_session(now, true);
        let mode = *self.play_mode.read();
        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let (win, reached_end) = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok((self.state_with_window(None), true));
            };
            let cur_win = maint.rebind_window(&self.db)?.clone();
            if self.is_automatic_queue(&cur_win.queue.id) {
                if mode == PlaybackOrderMode::Repeat {
                    let cur_ok = cur_win
                        .current
                        .as_ref()
                        .is_some_and(|c| self.is_entry_automatically_eligible(c).unwrap_or(true));
                    if cur_ok {
                        maint.on_track_ended(&self.db)?
                    } else if let Some(next_entry) =
                        self.find_eligible_automatic_entry(&cur_win.queue, 1, wrap, 100)?
                    {
                        let _ = edit_library_queue(
                            &self.db,
                            maint.queue_id(),
                            cur_win.queue.revision,
                            LibraryQueueEdit::Select {
                                entry_id: next_entry.entry_id,
                            },
                        )?;
                        (maint.rebind_window(&self.db)?.clone(), false)
                    } else {
                        (cur_win, true)
                    }
                } else if let Some(next_entry) =
                    self.find_eligible_automatic_entry(&cur_win.queue, 1, wrap, 100)?
                {
                    let _ = edit_library_queue(
                        &self.db,
                        maint.queue_id(),
                        cur_win.queue.revision,
                        LibraryQueueEdit::Select {
                            entry_id: next_entry.entry_id,
                        },
                    )?;
                    (maint.rebind_window(&self.db)?.clone(), false)
                } else {
                    (cur_win, true)
                }
            } else {
                maint.on_track_ended(&self.db)?
            }
        };

        let timer_act = self.sleep_timer.lock().on_boundary(reached_end, now);
        match timer_act {
            SleepTimerAction::StopNow => {
                self.finish_desktop_stop(now)?;
                return Ok((self.state_with_window(Some(win)), true));
            }
            SleepTimerAction::PauseNow => {
                if !reached_end && let Some(ref cur) = win.current {
                    let dur = entry_duration_seconds(cur);
                    self.clock.lock().begin(
                        PlaybackClockTransition {
                            track_id: cur.track_id.clone(),
                            position: 0.0,
                            duration: Some(dur),
                            rate: Some(1.0),
                            state: Some(PlaybackTransportState::Paused),
                        },
                        now,
                    );
                    self.sync_native_window(&win, mode, false, 0.0)?;
                    if let Some(stack) = self.native.get() {
                        let _ = stack.engine.pause();
                    }
                    return Ok((self.state_with_window(Some(win)), true));
                }
                let st = self.pause()?;
                return Ok((st, true));
            }
            SleepTimerAction::FadeGain(g) => {
                self.apply_sleep_fade_gain(g)?;
            }
            _ => {}
        }

        if reached_end {
            self.reset_ab_loop_for_entry(None, None);
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Ended, None, now);
            return Ok((self.state_with_window(Some(win)), true));
        }

        if let Some(ref cur) = win.current {
            let dur = entry_duration_seconds(cur);
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: 0.0,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Paused),
                },
                now,
            );
            self.sync_native_window(&win, mode, true, 0.0)?;
            self.confirm_queue_start(cur, mode);
        }
        Ok((self.state_with_window(Some(win)), false))
    }

    /// Switches playback order mode (`sequential`, `listLoop`, `repeat`, `shuffle`, `heart`).
    pub fn set_play_mode(&self, mode: PlaybackOrderMode) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let q_order = match mode {
            PlaybackOrderMode::Shuffle => QueueOrder::Shuffle,
            _ => QueueOrder::Original,
        };
        let q_mode = to_queue_play_mode(mode);

        let win = {
            let mut guard = self.maintainer.lock();
            if let Some(maint) = guard.as_mut() {
                let revision = maint.rebind_window(&self.db)?.queue.revision;
                let queue_id = maint.queue_id().to_string();
                let _ = edit_library_queue(
                    &self.db,
                    &queue_id,
                    revision,
                    LibraryQueueEdit::Mode {
                        play_mode: Some(q_mode),
                        order: q_order,
                    },
                )?;
                let next_win = maint.rebind_window(&self.db)?.clone();
                Some(next_win)
            } else {
                None
            }
        };
        *self.play_mode.write() = mode;
        self.poll_native(now_epoch_ms())?;
        self.remember_play_mode(mode)?;
        Ok(self.state_with_window(win))
    }

    pub(super) fn remember_play_mode(&self, mode: PlaybackOrderMode) -> CoreResult<()> {
        if let Some(store) = self.settings_store.get().and_then(std::sync::Weak::upgrade)
            && store.shared_snapshot().play_mode != mode
        {
            store.update(|s| s.play_mode = mode)?;
        }
        Ok(())
    }

    /// Acquire silence for the local song output only; queue, clock, mute preference and
    /// volume remain live. The final lease restores the user's *current* volume and fade.
    pub fn suppress_song_for_movie(self:&Arc<Self>)->CoreResult<MovieSongLease>{
        let locale = self.resolved_locale();
        let _serial=self.transport_serial.lock();
        let native=self.native().ok_or_else(||CoreError::NotFound(
            crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable").into(),
        ))?;
        if native.router.committed_config().exclusive{
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "独占音频模式下不支持 MV 原声",
                    "Original MV audio is not supported in exclusive audio mode",
                )
                .into(),
            ));
        }
        self.acquire_movie_lease(native)
    }
    /// Cycle the same presets as PlayerBar.vue, from the engine's acknowledged rate.
    pub fn cycle_playback_rate(&self) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        let stack = self
            .native
            .get()
            .ok_or_else(|| CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "音频引擎不可用",
                    "Audio engine is unavailable",
                )
                .into(),
            ))?;
        let presets = [0.75, 1., 1.25, 1.5, 2.];
        let rate = stack.engine.playback_info()?.playback_rate;
        let index = presets
            .iter()
            .position(|v| (v - rate).abs() < 0.001)
            .map_or(0, |i| (i + 1) % presets.len());
        let rate = stack.dsp.request_playback_rate(presets[index])?;
        self.poll_native(now_epoch_ms())?;
        Ok(rate)
    }
}
