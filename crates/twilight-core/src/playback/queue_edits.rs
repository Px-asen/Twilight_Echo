use super::*;

impl PlaybackCoordinator {
    /// Appends `items` to the active queue (creating a manual queue if none is bound),
    /// optionally starting playback on the first inserted item when `play_first` is true.
    pub fn enqueue_items(
        &self,
        items: &[QueueInsertItem],
        play_first: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if play_first {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
        if items.is_empty() {
            return Ok(self.snapshot());
        }
        let play_mode = *self.play_mode.read();
        let has_queue = self.maintainer.lock().is_some();
        if !has_queue {
            return self.load_tracks(items, 0, play_mode, "manual", play_first);
        }

        let (win, inserted_first_track) = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let cur_snap = maint.rebind_window(&self.db)?.queue.clone();
            let old_total = cur_snap.total;
            let res = edit_library_queue(
                &self.db,
                &q_id,
                cur_snap.revision,
                LibraryQueueEdit::Insert {
                    items: items.to_vec(),
                    before_entry_id: None,
                    after_entry_id: None,
                    preserve_duplicates: true,
                    is_extension: false,
                },
            )?;
            let mut next_win = maint.rebind_window(&self.db)?.clone();
            let mut jump_entry = None;
            if play_first
                && let Ok(page) = read_queue_page(&self.db, &q_id, old_total, 1)
                && let Some(first_inserted) = page.items.first()
            {
                let _ = edit_library_queue(
                    &self.db,
                    &q_id,
                    res.queue.revision,
                    LibraryQueueEdit::Select {
                        entry_id: first_inserted.entry_id.clone(),
                    },
                )?;
                next_win = maint.rebind_window(&self.db)?.clone();
                jump_entry = next_win.current.clone();
            }
            (next_win, jump_entry)
        };

        if let Some(ref cur) = inserted_first_track {
            let now = now_epoch_ms();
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
            self.sync_native_window(&win, play_mode, true, 0.0)?;
            self.confirm_queue_start(cur, play_mode);
        }

        Ok(self.state_with_window(Some(win)))
    }

    /// Library append starts playback only when there is no current queue entry.
    pub fn insert_library_tracks(
        &self,
        tracks: &[twilight_db::library::TrackRecord],
        next: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let items = tracks
            .iter()
            .map(|track| QueueInsertItem {
                track_id: track.id.clone(),
                snapshot_json: None,
            })
            .collect::<Vec<_>>();
        self.insert_prepared_items(&items,tracks,next,true,None)
    }
    pub(crate) fn insert_saved_member_items(&self,items:&[QueueInsertItem],next:bool,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{self.insert_prepared_items(items,&[],next,true,Some((expected,cancel)))}
    pub(crate) fn insert_browse_next(&self,item:QueueInsertItem,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        self.insert_prepared_items(&[item],&[],true,false,Some((expected,cancel)))
    }
    fn insert_prepared_items(&self,items:&[QueueInsertItem],tracks:&[twilight_db::library::TrackRecord],next:bool,start_empty:bool,fence:Option<(&PlaybackCoordinatorState,&std::sync::atomic::AtomicBool)>)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();if items.is_empty(){return Ok(self.snapshot())}self.poll_native(now_epoch_ms())?;
        let mode=*self.play_mode.read();
        if let Some((expected,cancel))=fence{self.check_search_transport(expected,cancel)?;}
        let before = self.snapshot();
        let Some(window) = before.window else {
            let order = if mode == PlaybackOrderMode::Shuffle {
                QueueOrder::Shuffle
            } else {
                QueueOrder::Original
            };
            let queue = twilight_db::queue::create_library_queue_fenced(
                &self.db,
                None,
                items,
                order,
                Some(to_queue_play_mode(mode)),
                Some(0),
                "manual",
                None,
                tracks,
            )?;
            return self.bind_queue(&queue.id, mode, start_empty, 0.);
        };
        twilight_db::queue::edit_library_queue_fenced(
            &self.db,
            &window.queue.id,
            window.queue.revision,
            LibraryQueueEdit::Insert {
                items:items.to_vec(),
                before_entry_id: None,
                after_entry_id: if next {
                    window.current.as_ref().map(|entry| entry.entry_id.clone())
                } else {
                    None
                },
                preserve_duplicates: true,
                is_extension: false,
            },
            tracks,
        )?;
        {
            let mut guard = self.maintainer.lock();
            let maintainer = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("active queue".into()))?;
            maintainer.rebind_window(&self.db)?;
        }
        if window.current.is_none() {
            return self.jump_to_queue_index(0, None, start_empty);
        }
        self.poll_native(now_epoch_ms())?;
        Ok(self.snapshot())
    }

    /// Fence the web index against both the queue identity and its local revision.
    pub(crate) fn apply_remote_queue_index(&self,id:&str,revision:i64,index:usize,remove:bool)->CoreResult<()> {
        let _transport=self.transport_serial.lock();
        if !self.maintainer.lock().as_ref().is_some_and(|q|q.queue_id()==id){return Err(CoreError::Conflict("queue_changed".into()));}
        if remove {self.remove_queue_index(index,Some(revision))?;}else{self.jump_to_queue_index(index,Some(revision),true)?;}
        Ok(())
    }

    /// The phone selects the exact occurrence it read, while the transport lock
    /// prevents a desktop queue replacement between the fence and adoption.
    pub(crate) fn select_remote_occurrence(&self, id: &str, revision: i64, index: usize, occurrence: &str) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        if !state.window.as_ref().is_some_and(|w| w.queue.id == id && w.queue.revision == revision) {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        let page = read_queue_page(&self.db, id, index, 1)?;
        if page.queue.revision != revision || !page.items.first().is_some_and(|e| e.entry_id == occurrence && e.position == index) {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        self.jump_to_queue_index(index, Some(revision), true)?;
        Ok(())
    }

    /// Keep the local queue stable while a zone transfer commits its durable owner.
    /// None means the operation contains no local member.
    pub(crate) fn with_zone_transfer<T>(&self, previous:Option<&PlaybackCoordinatorState>,commit:impl FnOnce()->CoreResult<T>)->CoreResult<T>{
        let _transport=self.transport_serial.lock();
        if let Some(previous)=previous {
            self.poll_native(now_epoch_ms())?;
            let current=self.snapshot();
            let key=|s:&PlaybackCoordinatorState|s.window.as_ref().map(|w|(w.queue.id.clone(),w.queue.revision,w.queue.selected_entry_id.clone()));
            if key(&current)!=key(previous){return Err(CoreError::Conflict("声区队列已变化".into()))}
        }
        commit()
    }

    pub(crate) fn replace_remote_queue(&self, previous: Option<&twilight_db::queue::LibraryQueueSnapshot>, items: &[QueueInsertItem], index: usize, play: bool) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        let expected = previous.map(|q| (q.id.as_str(), q.revision));
        if state.window.as_ref().map(|w| (w.queue.id.as_str(), w.queue.revision)) != expected {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        self.load_tracks(items, index, state.play_mode, "remote", play)?;
        Ok(())
    }

    pub(crate) fn edit_remote_queue(&self,id:&str,revision:i64,edit:LibraryQueueEdit)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();self.poll_native(now_epoch_ms())?;
        let (previous,window)={let mut guard=self.maintainer.lock();let owner=guard.as_mut().ok_or_else(||CoreError::NotFound("没有活动队列".into()))?;
            if owner.queue_id()!=id{return Err(CoreError::Conflict("queue_changed".into()))}
            let previous=owner.rebind_window(&self.db)?.current.as_ref().map(|e|e.entry_id.clone());
            edit_library_queue(&self.db,id,revision,edit)?;(previous,owner.rebind_window(&self.db)?.clone())};
        self.adopt_queue_edit(previous.as_deref(),window)
    }


    /// Selects queue item at `index` (optionally verifying `expected_revision`) and syncs native playback.

    pub fn jump_to_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
        let mode = *self.play_mode.read();
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        let win = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let page = read_queue_page(&self.db, &q_id, index, 1)?;
            if let Some(rev) = expected_revision
                && page.queue.revision != rev
            {
                return Err(CoreError::Conflict(format!(
                    "queue revision mismatch: expected {rev}, got {}",
                    page.queue.revision
                )));
            }
            let target = page
                .items
                .first()
                .ok_or_else(|| CoreError::NotFound(format!("queue index {index} out of bounds")))?;
            let _ = edit_library_queue(
                &self.db,
                &q_id,
                page.queue.revision,
                LibraryQueueEdit::Select {
                    entry_id: target.entry_id.clone(),
                },
            )?;
            maint.rebind_window(&self.db)?.clone()
        };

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
            self.sync_native_window(&win, mode, auto_play, 0.0)?;
            if auto_play {
                self.confirm_queue_start(cur, mode);
            }
        }
        Ok(self.state_with_window(Some(win)))
    }

    pub fn jump_to_queue_entry(
        &self,
        entry_id: &str,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
        self.interrupt_desktop_stop()?;
        let (index, revision) = self.queue_entry_position(entry_id)?;
        self.jump_to_queue_index(index, Some(revision), auto_play)
    }

    pub fn remove_queue_entry(&self, entry_id: &str) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        let (index, revision) = self.queue_entry_position(entry_id)?;
        self.remove_queue_index(index, Some(revision))
    }

    pub(super) fn queue_entry_position(&self, entry_id: &str) -> CoreResult<(usize, i64)> {
        let mut guard = self.maintainer.lock();
        let maintainer = guard
            .as_mut()
            .ok_or_else(|| CoreError::NotFound("no active queue".into()))?;
        let queue = maintainer.rebind_window(&self.db)?.queue.clone();
        let position: i64 = self.db.read(|connection| {
            connection
                .query_row(
                    "SELECT position FROM queue_entries WHERE queue_id=?1 AND entry_id=?2",
                    params![queue.id, entry_id],
                    |row| row.get(0),
                )
                .map_err(Into::into)
        })?;
        Ok((position as usize, queue.revision))
    }

    pub fn clear_queue(&self) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let window = {
            let mut guard = self.maintainer.lock();
            let Some(maintainer) = guard.as_mut() else {
                return Ok(self.state_with_window(None));
            };
            let queue = maintainer.rebind_window(&self.db)?.queue.clone();
            edit_library_queue(&self.db, &queue.id, queue.revision, LibraryQueueEdit::Clear)?;
            maintainer.rebind_window(&self.db)?.clone()
        };
        self.stop()?;
        *self.native_window.lock() = None;
        Ok(self.state_with_window(Some(window)))
    }

    pub fn clear_queue_fenced(
        &self,
        queue_id: &str,
        revision: i64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let locale = self.resolved_locale();
        let current = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?
            .queue;
        if current.id != queue_id || current.revision != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放队列已变化，请刷新后重试",
                    "Playback queue changed; refresh and retry",
                )
                .into(),
            ));
        }
        self.clear_queue()
    }

    /// Undo only the queue/revision observed by the caller. Cursor changes invalidate history.
    pub fn undo_queue(
        &self,
        queue_id: &str,
        expected_revision: i64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        // Settle a natural boundary before applying the caller's revision fence.
        self.poll_native(now_epoch_ms())?;
        let (previous, window) = {
            let mut guard = self.maintainer.lock();
            let maintainer = guard.as_mut().ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?;
            if maintainer.queue_id() != queue_id {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播放队列已变化，请刷新后重试",
                        "Playback queue changed; refresh and retry",
                    )
                    .into(),
                ));
            }
            let previous = maintainer
                .rebind_window(&self.db)?
                .current
                .as_ref()
                .map(|entry| entry.entry_id.clone());
            edit_library_queue(
                &self.db,
                queue_id,
                expected_revision,
                LibraryQueueEdit::Undo,
            )?;
            (previous, maintainer.rebind_window(&self.db)?.clone())
        };
        let previous_mode = *self.play_mode.read();
        if let Some(mode) = window.queue.play_mode
            && mode != to_queue_play_mode(previous_mode)
        {
            *self.play_mode.write() = match mode {
                QueuePlayMode::Sequential => PlaybackOrderMode::Sequential,
                QueuePlayMode::Loop => PlaybackOrderMode::ListLoop,
                QueuePlayMode::RepeatOne => PlaybackOrderMode::Repeat,
                QueuePlayMode::Shuffle => PlaybackOrderMode::Shuffle,
            };
        }
        let state = self.adopt_queue_edit(previous.as_deref(), window)?;
        if state.play_mode != previous_mode {
            self.remember_play_mode(state.play_mode)?;
        }
        Ok(state)
    }

    pub(super) fn adopt_queue_edit(
        &self,
        previous_entry: Option<&str>,
        window: QueuePlaybackWindow,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if window.current.as_ref().map(|entry| entry.entry_id.as_str()) == previous_entry {
            // Refresh native lookahead without loading, playing or seeking the current decoder.
            self.poll_native(now_epoch_ms())?;
        } else {
            self.stop()?;
            *self.native_window.lock() = None;
            if let Some(current) = &window.current {
                self.reset_ab_loop_for_entry(Some(current), None);
                // A structural edit chooses a paused row; only explicit Play resolves its audio.
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: current.track_id.clone(),
                        position: 0.,
                        duration: Some(entry_duration_seconds(current)),
                        rate: Some(1.),
                        state: Some(PlaybackTransportState::Paused),
                    },
                    now_epoch_ms(),
                );
            }
        }
        Ok(self.state_with_window(Some(window)))
    }

    /// Removes queue item at `index` (optionally verifying `expected_revision`).
    pub fn remove_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let (prev_entry_id, win) = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let prev_id = maint
                .current_window()
                .and_then(|w| w.current.as_ref())
                .map(|c| c.entry_id.clone());
            let page = read_queue_page(&self.db, &q_id, index, 1)?;
            if let Some(rev) = expected_revision
                && page.queue.revision != rev
            {
                return Err(CoreError::Conflict(format!(
                    "queue revision mismatch: expected {rev}, got {}",
                    page.queue.revision
                )));
            }
            let target = page
                .items
                .first()
                .ok_or_else(|| CoreError::NotFound(format!("queue index {index} out of bounds")))?;
            let _ = edit_library_queue(
                &self.db,
                &q_id,
                page.queue.revision,
                LibraryQueueEdit::Remove {
                    entry_ids: vec![target.entry_id.clone()],
                },
            )?;
            (prev_id, maint.rebind_window(&self.db)?.clone())
        };

        self.adopt_queue_edit(prev_entry_id.as_deref(), win)
    }

    pub fn current_favorite(&self) -> CoreResult<bool> {
        let state = self.snapshot();
        let Some(entry) = state.window.as_ref().and_then(|w| w.current.as_ref()) else {
            return Ok(false);
        };
        self.entry_favorite(entry)
    }

    pub(crate) fn entry_favorite(&self, entry: &QueueEntryView) -> CoreResult<bool> {
        let track = self.db.read(|conn| twilight_db::queue_playlist::snapshot(conn, entry))?;
        Ok(twilight_db::music_search::favorite_states(&self.db, &[track])?[0])
    }

    pub(crate) fn toggle_entry_favorite(&self,expected:&str)->CoreResult<bool>{
        let _serial=self.transport_serial.lock();
        if self.snapshot().window.as_ref().and_then(|w|w.current.as_ref()).map(|e|e.entry_id.as_str())!=Some(expected){
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "播放条目已变化",
                    "Playback item has changed",
                )
                .into(),
            ));
        }
        self.toggle_current_favorite()
    }
    pub fn toggle_current_favorite(&self) -> CoreResult<bool> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        let entry = state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "当前没有歌曲",
                        "No track is currently active",
                    )
                    .into(),
                )
            })?;
        let revision = twilight_db::library::get_browse_revision(&self.db, "library")?;
        let (track, versions) = self.db.read(|conn| {
            Ok((
                twilight_db::queue_playlist::snapshot(conn, entry)?,
                twilight_db::music_search::read_versions(conn)?.0,
            ))
        })?;
        let liked = !twilight_db::music_search::favorite_states(&self.db, std::slice::from_ref(&track))?[0];
        twilight_db::music_search::set_favorites(
            &self.db,
            &[track],
            revision,
            &versions,
            liked,
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        Ok(liked)
    }
}
