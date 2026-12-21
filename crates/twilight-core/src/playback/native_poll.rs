use super::*;

impl PlaybackCoordinator {
    /// Discard headless PCM after decoding; remote receivers retain their own consumption cadence.
    pub(crate) fn consume_headless_pcm(&self, frames: usize) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let Some(native) = self.native.get() else { return Ok(()); };
        if self.is_managed_cast() || native.router.committed_config().output.as_str() != "bridge-pcm" {
            return Ok(());
        }
        let mut remaining = frames.min(24_000);
        while remaining > 0 {
            let count = remaining.min(2048);
            let _ = native.engine.pull_bridge_pcm_timeline(count, 2, 65_536)?;
            remaining -= count;
        }
        Ok(())
    }

    /// Reads live [`PlaybackInfo`] directly from native `tae::Engine` if attached.
    pub fn native_playback_info(&self) -> CoreResult<Option<PlaybackInfo>> {
        let Some(stack) = self.native.get() else {
            return Ok(None);
        };
        stack.engine.playback_info().map(Some).map_err(Into::into)
    }

    /// Reuses the coordinator's last host poll for presentation. Queue metadata
    /// only consumes decoder facts from the same acknowledged occurrence.
    pub fn observed_native_playback_info(
        &self,
        entry_id: Option<&str>,
    ) -> Option<Arc<PlaybackInfo>> {
        let stack = self.native.get()?;
        let cached = self.observed_native.lock();
        let cached = cached.as_ref()?;
        if cached.generation != stack.engine.generation()
            || entry_id.is_some() && cached.entry_id.as_deref() != entry_id
        {
            return None;
        }
        Some(Arc::clone(&cached.info))
    }

    pub(super) fn drain_host_crash_events(&self, min_gen: u64) -> bool {
        self.engine_events.lock().drain_has_crash(min_gen)
    }

    fn handle_native_host_crash(&self, stack: &NativeAudioStack, new_gen: u64, now_ms: i64) {
        self.last_engine_generation.store(new_gen, Ordering::Release);
        *self.native_window.lock() = None;
        *self.stream_title.lock() = None;
        self.automix.invalidate(Some(stack), "service_changed");
        let snap = self.clock.lock().snapshot().clone();
        if matches!(
            snap.state,
            PlaybackTransportState::Playing
                | PlaybackTransportState::Loading
                | PlaybackTransportState::Stalled
        ) {
            self.pause_listening_session(now_ms);
            let live_pos = self.clock.lock().position_at(now_ms);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: snap.track_id.clone(),
                    position: live_pos,
                    duration: Some(snap.duration),
                    rate: Some(snap.rate),
                    state: Some(if snap.track_id.is_empty() {
                        PlaybackTransportState::Idle
                    } else {
                        PlaybackTransportState::Paused
                    }),
                },
                now_ms,
            );
        }
    }

    pub(super) fn poll_hotplug_if_due(&self, stack: &NativeAudioStack, info: &PlaybackInfo, now_ms: i64) {
        let committed = stack.router.committed_config();
        let interval_ms = if tae::router::is_default_device_alias(&committed.device_id) {
            1_000
        } else {
            5_000
        };
        let diag_sig = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            info.output_info.actual_backend,
            info.output_info.actual_device_name,
            info.output_info.device_path_kind,
            info.diagnostics.device_lost_count,
            info.diagnostics.driver_restart_count,
            info.diagnostics.driver_xrun_count,
            info.device_recovered,
            info.recovery_count,
        );
        let should_poll = {
            let mut state = self.hotplug.lock();
            match state.last_poll_at_ms {
                None => {
                    state.last_poll_at_ms = Some(now_ms);
                    state.last_diag_signature = diag_sig;
                    true
                }
                Some(last_ms) => {
                    let diag_changed = state.last_diag_signature != diag_sig;
                    let elapsed = now_ms.saturating_sub(last_ms);
                    if diag_changed || elapsed >= interval_ms {
                        state.last_poll_at_ms = Some(now_ms);
                        state.last_diag_signature = diag_sig;
                        true
                    } else {
                        false
                    }
                }
            }
        };
        if should_poll {
            match stack.router.sync_hotplug() {
                Ok(tae::HotplugAction::DeviceDisconnected { missing_device_id }) => {
                    *self.route_warning.lock() = Some(match self.resolved_locale() {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("音频输出设备已断开: {missing_device_id}")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Audio output device disconnected: {missing_device_id}")
                        }
                    });
                }
                Ok(
                    tae::HotplugAction::FollowDefault { .. }
                    | tae::HotplugAction::DeviceRebound { .. },
                ) => {
                    *self.route_warning.lock() = None;
                }
                Ok(tae::HotplugAction::Unchanged) => {}
                Err(err) => {
                    tracing::debug!(error = %err, "sync_hotplug failed during poll_native");
                }
            }
        }
    }

    /// Adopts native progress and natural advancement. An acknowledged rebind replaces only
    /// lookahead; it never calls load/play/seek on a stream already owned by the engine.
    pub(super) fn poll_native(&self, now_ms: i64) -> CoreResult<()> {
        if self.is_managed_cast() {
            *self.observed_native.lock() = None;
            return Ok(());
        }
        let Some(stack) = self.native.get() else {
            return Ok(());
        };
        let expected_gen = self.last_engine_generation.load(Ordering::Acquire);
        let saw_crash = self.drain_host_crash_events(expected_gen);
        let gen_now = stack.engine.generation();
        if saw_crash || gen_now != expected_gen {
            self.handle_native_host_crash(stack, gen_now, now_ms);
            return Ok(());
        }
        let epoch = self.clock.lock().snapshot().epoch;
        let info = match stack.engine.playback_info() {
            Ok(info) => Arc::new(info),
            Err(err) => {
                *self.observed_native.lock() = None;
                let gen_after = stack.engine.generation();
                let post_crash = self.drain_host_crash_events(expected_gen);
                if post_crash
                    || gen_after != expected_gen
                    || stack.engine.host_unavailable_reason().is_some()
                    || matches!(
                        err,
                        tae::TaeError::NotInitialized
                            | tae::TaeError::ProcessFailed { .. }
                            | tae::TaeError::Io(_)
                            | tae::TaeError::EngineOperation(_)
                    )
                {
                    self.handle_native_host_crash(stack, gen_after, now_ms);
                    return Ok(());
                }
                return Err(err.into());
            }
        };
        self.automix.sync_native_info(&info);
        self.sync_auto_dsp_scene_if_changed(stack, &info);
        self.poll_hotplug_if_due(stack, &info, now_ms);
        let mut cursor_guard = self.native_window.lock();
        let entry_id = cursor_guard
            .as_ref()
            .filter(|cursor| !cursor.failed && cursor.revision == info.queue_revision)
            .and_then(|cursor| cursor.items.get(usize::try_from(info.queue_index).ok()?))
            .filter(|item| item.source == info.source)
            .map(|item| item.id.clone());
        *self.observed_native.lock() = Some(NativePlaybackObservation {
            generation: gen_now,
            entry_id,
            info: Arc::clone(&info),
        });
        let Some(cursor) = cursor_guard.as_mut() else {
            return Ok(());
        };
        if cursor.failed
            || info.queue_revision != cursor.revision
            || self.clock.lock().snapshot().epoch != epoch
        {
            return Ok(());
        }
        let Some(item) = usize::try_from(info.queue_index)
            .ok()
            .and_then(|i| cursor.items.get(i))
        else {
            return Ok(());
        };
        if info.source != item.source {
            return Ok(());
        }
        let mode = *self.play_mode.read();
        let (win, advanced, is_auto) = {
            let mut guard = self.maintainer.lock();
            let Some(maintainer) = guard.as_mut() else {
                return Ok(());
            };
            let win = maintainer.shared_window();
            let is_auto = win.queue.source_kind == "streaming" && self.is_automatic_queue(&win.queue.id);
            let advanced = win.current.as_ref().is_none_or(|c| c.entry_id != item.id);
            if advanced {
                let expected_next = win
                    .next
                    .as_ref()
                    .is_some_and(|next| next.entry_id == item.id)
                    || (is_auto && cursor.items.get(1).is_some_and(|n| n.id == item.id));
                if !expected_next {
                    return Err(CoreError::Conflict(
                        "native occurrence is outside the acknowledged SQLite window".into(),
                    ));
                }
                edit_library_queue(
                    &self.db,
                    &win.queue.id,
                    win.queue.revision,
                    LibraryQueueEdit::Select {
                        entry_id: item.id.clone(),
                    },
                )?;
                maintainer.rebind_window(&self.db)?;
                (maintainer.shared_window(), true, is_auto)
            } else {
                (win, false, is_auto)
            }
        };
        let Some(current) = &win.current else {
            *self.stream_title.lock() = None;
            return Ok(());
        };
        {
            let title = info.stream_title.trim();
            let live = !title.is_empty()
                && NativeStreamKind::is_live(&mut cursor.stream_kind, &win, info.duration);
            let mut cached = self.stream_title.lock();
            if !live {
                *cached = None;
            } else if cached.as_ref().is_none_or(|(id, text)| *id != current.entry_id || text != title) {
                *cached = Some((current.entry_id.clone(), title.to_owned()));
            }
        }
        let boundary = info.natural_boundaries.track_serial > cursor.track_serial;
        if is_auto
            && (advanced || (boundary && mode == PlaybackOrderMode::Repeat))
            && !self.is_entry_automatically_eligible(current).unwrap_or(true)
        {
            drop(cursor_guard);
            let _ = self.step_queue(1, true);
            return Ok(());
        }
        self.bpm.observe(current,&info.source,info.state==PlaybackState::Playing,&stack.analysis_pool);
        if let Some(settings)=stack.dsp.try_loudnorm_settings(){self.loudnorm.observe(item,settings,&info,&stack.analysis_pool);}
        // Native emits this only for the acknowledged logical end marker.
        let queue_end = info.natural_boundaries.queue_serial > cursor.queue_serial;
        if boundary && !advanced && win.next.is_none() && mode != PlaybackOrderMode::Repeat {
            cursor.terminal_boundary = true;
        }
        let clock_state = self.clock.lock().snapshot().state;
        let transport = match info.state {
            PlaybackState::Playing => PlaybackTransportState::Playing,
            PlaybackState::Paused => PlaybackTransportState::Paused,
            PlaybackState::Buffering => PlaybackTransportState::Loading,
            PlaybackState::Error => PlaybackTransportState::Stalled,
            PlaybackState::Stopped
                if cursor.terminal_boundary || clock_state == PlaybackTransportState::Ended =>
            {
                PlaybackTransportState::Ended
            }
            PlaybackState::Stopped if clock_state == PlaybackTransportState::Paused => {
                PlaybackTransportState::Paused
            }
            PlaybackState::Stopped => PlaybackTransportState::Idle,
        };
        if advanced || (boundary && mode == PlaybackOrderMode::Repeat) {
            if advanced {
                self.reset_ab_loop_for_entry(Some(current), Some(info.duration));
            }
            self.finish_listening_session(now_ms, boundary);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: current.track_id.clone(),
                    position: info.position,
                    duration: Some(info.duration),
                    rate: Some(info.playback_rate),
                    state: Some(transport),
                },
                now_ms,
            );
            *self.last_played_entry.lock() = None;
            self.record_played_entry(current, mode, now_ms);
            if transport == PlaybackTransportState::Playing {
                self.start_listening_session(current, now_ms, true);
            }
        } else {
            let (expected_rewind, soft_loop_seek) = {
                let mut clock = self.clock.lock();
                let prev_obs = clock.last_observed_position();
                let epoch = clock.snapshot().epoch;
                let (rewind_ok, soft_a) = {
                    let ab = self.ab_loop.lock();
                    let rew = ab.is_wraparound_rewind(prev_obs, info.position);
                    let st = ab.current();
                    let soft = if st.mode == AbLoopMode::Soft
                        && transport == PlaybackTransportState::Playing
                    {
                        st.a.zip(st.b)
                            .filter(|&(_, b)| info.position + 0.02 >= b)
                            .map(|(a, _)| a)
                    } else {
                        None
                    };
                    (rew, soft)
                };
                clock.ingest(PlaybackClockSample {
                    track_id: current.track_id.clone(),
                    epoch,
                    position: info.position,
                    duration: Some(info.duration),
                    rate: Some(info.playback_rate),
                    state: Some(transport),
                    sampled_at_ms: now_ms,
                    source: PlaybackSampleSource::NativeInfo,
                    expected_rewind: rewind_ok,
                });
                (rewind_ok, soft_a)
            };
            if expected_rewind
                && let Some(session) = self.listening_tracker.lock().as_mut()
            {
                session.last_position_sec = info.position;
            }
            if let Some(target_a) = soft_loop_seek {
                cursor.track_serial = info.natural_boundaries.track_serial;
                cursor.queue_serial = info.natural_boundaries.queue_serial;
                drop(cursor_guard);
                let _ = self.seek_internal(target_a, false);
                return Ok(());
            }
        }
        // A progress tick (including an A–B rewind) is not a bookmark write.
        if clock_state == PlaybackTransportState::Playing && transport != PlaybackTransportState::Playing && !boundary && !advanced && !cursor.terminal_boundary {
            self.pause_listening_session(now_ms);
        }
        cursor.track_serial = info.natural_boundaries.track_serial;
        cursor.queue_serial = info.natural_boundaries.queue_serial;
        let pref_rev = if is_auto {
            self.preferences_revision()
        } else {
            cursor.preferences_rev
        };
        let items = self.native_items_for_queue(&win, mode, is_auto, &mut cursor.base_items);
        let native_mode = to_native_play_mode_str(mode);
        let mut rebound_items = false;
        if cursor.items != items || cursor.mode != native_mode || cursor.preferences_rev != pref_rev {
            let items_changed = cursor.items != items;
            cursor.failed = true;
            if !stack
                .engine
                .rebind_queue(&items, 0, native_mode, Some(item), info.queue_index)?
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "原生队列已变化，后台续播衔接未完成",
                        "Native queue changed; background transition did not complete",
                    )
                    .into(),
                ));
            }
            cursor.items = items;
            cursor.revision = stack.engine.queue_state()?.revision;
            cursor.mode = native_mode.into();
            cursor.preferences_rev = pref_rev;
            cursor.failed = false;
            if items_changed {
                self.automix
                    .invalidate_if_active(Some(stack), "next_source_changed");
                rebound_items = true;
            }
        }
        if !rebound_items {
            if win.next.is_some() && cursor.items.len() >= 2 {
                self.automix
                    .observe(stack, &win, &cursor.items[0], &cursor.items[1], &info);
            } else {
                self.automix
                    .invalidate_if_active(Some(stack), "new_preparation");
            }
        }
        self.record_played_entry(current, mode, now_ms);
        if transport == PlaybackTransportState::Ended {
            self.finish_listening_session(now_ms, cursor.terminal_boundary);
        }
        drop(cursor_guard);
        if boundary {
            let mut timer = self.sleep_timer.lock();
            let at = if timer
                .state()
                .is_some_and(|s| s.mode == SleepTimerMode::QueueEnd)
            {
                info.natural_boundaries.queue_time_ms
            } else {
                info.natural_boundaries.track_time_ms
            };
            let action = timer.on_boundary(queue_end, at as i64);
            drop(timer);
            match action {
                SleepTimerAction::StopNow => self.finish_desktop_stop(now_ms)?,
                SleepTimerAction::PauseNow => {
                    self.pause()?;
                }
                SleepTimerAction::FadeGain(gain) => self.apply_sleep_fade_gain(gain)?,
                _ => {}
            }
        }
        Ok(())
    }
}
