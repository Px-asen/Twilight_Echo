use super::*;

impl PlaybackCoordinator {
    /// Creates a new SQLite queue from `items`, binds the 2-slot maintainer, feeds `[current, next]`
    /// to `tae::Engine` (if connected), and starts playback if `auto_play` is `true`.
    pub fn load_tracks(
        &self,
        items: &[QueueInsertItem],
        start_index: usize,
        play_mode: PlaybackOrderMode,
        source_kind: &str,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let q_order = match play_mode {
            PlaybackOrderMode::Shuffle => QueueOrder::Shuffle,
            _ => QueueOrder::Original,
        };
        let q_mode = to_queue_play_mode(play_mode);
        let q_snap = create_library_queue(
            &self.db,
            None,
            items,
            q_order,
            Some(q_mode),
            Some(start_index),
            source_kind,
            None,
        )?;
        self.bind_new_list(&q_snap.id, play_mode, auto_play)
    }

    /// Stage the selected stream and route its native acknowledgment to its owner.
    /// A rejected station stays selected for retry; the podcast page restores its old window.
    pub(crate) fn play_stream_page_window(
        &self,
        items: &[QueueInsertItem],
        index: usize,
        position: f64,
        duration: f64,
        owner: StreamPage,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.ensure_audio_recovered()?;
        let locale = self.resolved_locale();
        let stack = self
            .native
            .get()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                        .into(),
                )
            })?;
        if index >= items.len() {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    locale,
                    "所选项目位置不存在",
                    "Selected item index does not exist",
                )
                .into(),
            ));
        }
        let previous = self.snapshot();
        // Electron restores normal speed when leaving a podcast, without changing the user's
        // unrelated DSP rate on ordinary station-to-station switches.
        let leaving_podcast = previous
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .is_some_and(|e| {
                e.snapshot_json
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                    .is_some_and(|s| s["source"] == "podcast")
            });
        let (kind, requested_rate) = match owner {
            StreamPage::Radio => ("radio", leaving_podcast.then_some(1.)),
            StreamPage::Podcast { rate } => ("podcast", Some(rate)),
        };
        // A directly selected collection leaves Heart mode, like CorePlaybackSession::stagePages.
        let mode = if previous.play_mode == PlaybackOrderMode::Heart {
            PlaybackOrderMode::Sequential
        } else {
            previous.play_mode
        };
        let queue = create_library_queue(
            &self.db,
            None,
            items,
            if mode == PlaybackOrderMode::Shuffle {
                QueueOrder::Shuffle
            } else {
                QueueOrder::Original
            },
            Some(to_queue_play_mode(mode)),
            Some(index),
            kind,
            None,
        )?;
        let staged = LibraryNativeQueueMaintainer::bind(&self.db, &queue.id)?;
        let window = staged.current_window().cloned().ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "播放队列为空", "Playback queue is empty").into(),
            )
        })?;
        let selected = window.current.as_ref().ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "所选项目不可用", "Selected item is unavailable").into(),
            )
        })?;
        if selected.track_id != items[index].track_id {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "所选项目与准备的队列不一致",
                    "Selected item does not match the prepared queue",
                )
                .into(),
            ));
        }
        let prev_info = stack.engine.playback_info()?;
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let accept = (|| -> CoreResult<f64> {
            self.sync_native_window_inner(&window, mode, true, position, false)?;
            match requested_rate {
                Some(rate) => Ok(stack.dsp.request_playback_rate(rate)?),
                None => Ok(stack.engine.playback_info()?.playback_rate),
            }
        })();
        let rate = match accept {
            Ok(rate) => rate,
            Err(err) if matches!(owner, StreamPage::Radio) => {
                // Source-owned radio adopts the attempted occurrence on native Load/Play
                // failure (CorePlaybackSession.load / failStopped). Do not resume the old
                // station: it no longer owns this decoder. Preflight errors above retain it.
                let now = now_epoch_ms();
                self.finish_listening_session(now, false);
                *self.unconfirmed_radio_queue.lock() = Some(queue.id.clone());
                *self.maintainer.lock() = Some(staged);
                *self.play_mode.write() = mode;
                *self.native_window.lock() = None;
                *self.stream_title.lock() = None;
                self.reset_ab_loop_for_entry(Some(selected), Some(0.));
                let stopped = stack
                    .engine
                    .stop()
                    .and_then(|_| stack.engine.playback_info());
                let confirmed = stopped
                    .as_ref()
                    .is_ok_and(|s| s.state == tae::PlaybackState::Stopped);
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: selected.track_id.clone(),
                        position: 0.,
                        duration: Some(0.),
                        rate: Some(1.),
                        state: Some(if confirmed {
                            PlaybackTransportState::Idle
                        } else {
                            PlaybackTransportState::Stalled
                        }),
                    },
                    now,
                );
                if !confirmed {
                    return Err(CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("电台打开失败：{err}；未能确认音频已停止")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to open station: {err}; could not confirm audio stopped")
                        }
                    }));
                }
                return Err(err);
            }
            Err(err) => {
                // TAE_Play can stop the previous pipeline before rejecting the incoming
                // decoder. Restore its confirmed current + next, position, transport and rate.
                let restore = (|| -> CoreResult<()> {
                    if let Some(ref w) = previous.window
                        && w.current.is_some()
                    {
                        let playing = matches!(
                            previous.clock.state,
                            PlaybackTransportState::Playing | PlaybackTransportState::Loading
                        );
                        let pos = if prev_info.position.is_finite() {
                            prev_info.position.max(0.)
                        } else {
                            previous.clock.position
                        };
                        self.sync_native_window_inner(w, previous.play_mode, playing, pos, false)?;
                        self.clock
                            .lock()
                            .seek(pos, Some(previous.clock.state), now_epoch_ms());
                        if requested_rate.is_some() {
                            stack.dsp.request_playback_rate(prev_info.playback_rate)?;
                        }
                    } else {
                        stack.engine.stop()?;
                    }
                    Ok(())
                })();
                if let Err(rollback) = restore {
                    self.clock.lock().set_transport(
                        PlaybackTransportState::Paused,
                        None,
                        now_epoch_ms(),
                    );
                    return Err(CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("播放启动失败：{err}；原播放无法恢复：{rollback}")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to start playback: {err}; unable to restore previous playback: {rollback}")
                        }
                    }));
                }
                return Err(err);
            }
        };
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        *self.maintainer.lock() = Some(staged);
        *self.play_mode.write() = mode;
        self.reset_ab_loop_for_entry(Some(selected), Some(duration));
        self.clock.lock().begin(
            PlaybackClockTransition {
                track_id: selected.track_id.clone(),
                position,
                duration: Some(duration),
                rate: Some(rate),
                state: Some(PlaybackTransportState::Playing),
            },
            now,
        );
        *self.last_played_entry.lock() = None;
        self.record_played_entry(selected, mode, now);
        self.start_listening_session(selected, now, true);
        if matches!(owner, StreamPage::Radio) {
            self.unconfirmed_radio_queue.lock().take();
            self.save_playback_session(*self.resume_mode.read())?;
        }
        Ok(self.state_with_window(Some(window)))
    }

    pub fn load_playlist(
        &self,
        view: &twilight_db::playlist_view::PlaylistSnapshot,
        start_index: usize,
        play_mode: PlaybackOrderMode,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let order = if play_mode == PlaybackOrderMode::Shuffle {
            QueueOrder::Shuffle
        } else {
            QueueOrder::Original
        };
        let queue = twilight_db::queue::create_playlist_queue(
            &self.db,
            view,
            order,
            to_queue_play_mode(play_mode),
            start_index,
        )?;
        self.bind_new_list(&queue.id, play_mode, true)
    }

    pub fn play_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.apply_search_item(
            expected,
            library_revision,
            versions,
            item,
            track,
            cancel,
            false,
        )
    }

    pub fn enqueue_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.apply_search_item(
            expected,
            library_revision,
            versions,
            item,
            track,
            cancel,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
        append: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let current = self.check_search_transport(expected, cancel)?;
        if append && let Some(window) = current.window {
            twilight_db::music_search::append_to_queue(
                &self.db,
                &window.queue,
                library_revision,
                versions,
                item,
                track,
            )?;
            if let Some(maintainer) = self.maintainer.lock().as_mut() {
                maintainer.rebind_window(&self.db)?;
            }
            if window.current.is_none() {
                return self.jump_to_queue_index(0, None, true);
            }
            self.poll_native(now_epoch_ms())?;
            return Ok(self.snapshot());
        }
        let queue = twilight_db::music_search::create_playback_queue(
            &self.db,
            library_revision,
            versions,
            item,
            track,
        )?;
        self.bind_queue(&queue.id, PlaybackOrderMode::Sequential, true, 0.)
    }

    pub(crate) fn play_prepared_collection(
        &self,
        expected: &PlaybackCoordinatorState,
        cancel: &std::sync::atomic::AtomicBool,
        create: impl FnOnce(
            &twilight_db::TwilightDb,
        ) -> twilight_db::DbResult<twilight_db::queue::LibraryQueueSnapshot>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.play_prepared_list(expected,cancel,PlaybackOrderMode::Sequential,create)
    }
    pub(crate) fn play_prepared_list(&self,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool,mode:PlaybackOrderMode,create:impl FnOnce(&twilight_db::TwilightDb)->twilight_db::DbResult<twilight_db::queue::LibraryQueueSnapshot>)->CoreResult<PlaybackCoordinatorState>{
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected, cancel)?;
        let q = create(&self.db)?;
        self.bind_new_list(&q.id, mode, true)
    }

    pub(crate) fn play_local_search_query(
        &self,
        expected: &PlaybackCoordinatorState,
        page: &crate::SongSearchPage,
        items: &[QueueInsertItem],
        selected: usize,
        track: &twilight_db::library::TrackRecord,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected, cancel)?;
        let queue = twilight_db::music_search::create_search_queue(
            &self.db,
            page.library_revision,
            &page.version_stamp,
            items,
            selected,
            Some(track),
            Some(cancel),
        )?;
        self.bind_queue(&queue.id, PlaybackOrderMode::Sequential, true, 0.)
    }

    /// Bind the actual order in the local detail, fencing both search identity and transport.
    pub fn play_collection_view(
        &self,
        expected: &PlaybackCoordinatorState,
        view: &mut crate::library_view::LibraryView,
        index: usize,
        mode: PlaybackOrderMode,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let track = view
            .rows(index..index.saturating_add(1))?
            .pop()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "当前详情没有所选歌曲",
                        "Selected track was not found in current details",
                    )
                    .into(),
                )
            })?
            .1;
        let (ids, _) = view.collection_queue().ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "当前详情不属于本地集合",
                "Current details do not belong to a local collection",
            ))
        })?;
        if ids.get(index) != Some(&track.id) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "集合中的所选歌曲已变化",
                    "Selected track in the collection has changed",
                )
                .into(),
            ));
        }
        self.play_displayed_library(expected,view.query_window(),&view.query_fence(),Some(index),mode,"search",cancel)
    }
    /// Bind the captured table order without hydrating all metadata or guessing a row by title.
    pub fn play_displayed_library(&self,expected:&PlaybackCoordinatorState,view:&twilight_db::library::QueryWindowSnapshot,fence:&twilight_db::library::QueryFence,selected:Option<usize>,mode:PlaybackOrderMode,source:&str,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected,cancel)?;
        let order=if mode==PlaybackOrderMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original};
        let queue=twilight_db::queue::create_fenced_view_queue(&self.db,view,fence,selected,order,to_queue_play_mode(mode),source,cancel)?;
        self.bind_new_list(&queue.id, mode, true)
    }
    pub(super) fn check_search_transport(
        &self,
        expected: &PlaybackCoordinatorState,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.poll_native(now_epoch_ms())?;
        let current = self.snapshot();
        let selection = |s: &PlaybackCoordinatorState| {
            s.window.as_ref().map(|w| {
                (
                    w.queue.id.clone(),
                    w.queue.revision,
                    w.queue.selected_entry_id.clone(),
                )
            })
        };
        let locale = self.resolved_locale();
        if cancel.load(std::sync::atomic::Ordering::Acquire)
            || selection(&current) != selection(expected)
            || current.clock.epoch != expected.clock.epoch
            || current.clock.state != expected.clock.state
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放状态已变化，已取消搜索播放请求",
                    "Playback state changed; search playback request cancelled",
                )
                .into(),
            ));
        }
        if self.native.get().is_none() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                    .into(),
            ));
        }
        Ok(current)
    }

    // Shuffle All creates an already shuffled queue instead of calling set_play_mode.
    // Binding an existing session or starting a source with a fixed order isn't a mode choice.
    fn bind_new_list(
        &self,
        queue_id: &str,
        mode: PlaybackOrderMode,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let shuffle_all = mode == PlaybackOrderMode::Shuffle && *self.play_mode.read() != mode;
        let state = self.bind_queue(queue_id, mode, auto_play, 0.)?;
        if shuffle_all {
            self.remember_play_mode(mode)?;
        }
        Ok(state)
    }

    /// Binds an existing SQLite queue ID and synchronizes the 2-slot active+next window.
    pub fn bind_queue(
        &self,
        queue_id: &str,
        play_mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.bind_queue_with_position(queue_id, play_mode, auto_play, |_| start_position_sec)
    }

    pub(super) fn bind_queue_with_position(
        &self,
        queue_id: &str,
        play_mode: PlaybackOrderMode,
        auto_play: bool,
        position_for: impl FnOnce(&QueueEntryView) -> f64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        let maint = LibraryNativeQueueMaintainer::bind(&self.db, queue_id)?;
        let win = maint.current_window().cloned();
        *self.maintainer.lock() = Some(maint);
        *self.play_mode.write() = play_mode;
        *self.stream_title.lock() = None;

        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let start_position_sec = position_for(cur);
            let dur = entry_duration_seconds(cur);
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: start_position_sec,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Paused),
                },
                now,
            );
            self.sync_native_window(w, play_mode, auto_play, start_position_sec)?;
            if auto_play {
                self.confirm_queue_start(cur, play_mode);
            }
        } else {
            self.reset_ab_loop_for_entry(None, None);
            self.clock.lock().reset(now);
            if let Some(stack) = self.native.get() {
                let _ = stack.engine.stop();
            }
        }

        Ok(self.state_with_window(win))
    }
}
