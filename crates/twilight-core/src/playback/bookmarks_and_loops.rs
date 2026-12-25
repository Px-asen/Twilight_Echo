use super::*;

impl PlaybackCoordinator {
    pub(super) fn current_entry_with_duration(&self) -> (Option<QueueEntryView>, f64, bool) {
        let entry = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().and_then(|w| w.current.clone()));
        let clock_dur = self.clock.lock().snapshot().duration;
        match entry {
            Some(e) => {
                let dur = if clock_dur > 0.0 {
                    clock_dur
                } else {
                    entry_duration_seconds(&e)
                };
                let live = playback_ab_loop::is_live_stream_entry(&e, dur);
                (Some(e), dur, live)
            }
            None => (None, 0.0, false),
        }
    }

    pub(super) fn reset_ab_loop_for_entry(&self, entry: Option<&QueueEntryView>, duration_hint: Option<f64>) {
        let (occ, available) = match entry {
            Some(e) => {
                let dur = duration_hint.unwrap_or_else(|| entry_duration_seconds(e));
                (
                    Some(e.entry_id.clone()),
                    !playback_ab_loop::is_live_stream_entry(e, dur),
                )
            }
            None => (None, false),
        };
        let had_loop = self.ab_loop.lock().reset_for_occurrence(occ, available);
        if had_loop && let Some(stack) = self.native.get() {
            let _ = stack.engine.set_loop_range(-1.0, -1.0);
        }
    }

    pub(super) fn reapply_active_ab_loop(&self, stack: &NativeAudioStack) {
        let active_native = {
            let ab = self.ab_loop.lock();
            let st = ab.current();
            if st.mode == AbLoopMode::Native {
                st.a.zip(st.b)
            } else {
                None
            }
        };
        if let Some((a, b)) = active_native
            && stack.engine.set_loop_range(a, b).is_err()
        {
            self.ab_loop.lock().commit_active_mode(false);
        }
    }

    /// Returns the occurrence-scoped A–B loop state for the active track.
    pub fn ab_loop_state(&self) -> AbLoopState {
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        self.ab_loop.lock().state_for(occ, entry.is_some() && !live)
    }

    /// Sets A–B loop start point (`A`), clearing `B` if `B <= A` or arming native/soft loop if `B > A`.
    pub fn set_ab_loop_a(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let pos = position_sec.unwrap_or_else(|| self.clock.lock().position_at(now_epoch_ms()));
        let locale = self.resolved_locale();
        let arm = self.ab_loop.lock().prepare_set_a_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            pos,
            dur,
            locale,
        )?;
        let native_confirmed = match arm {
            (Some(a), Some(b)) => self
                .native
                .get()
                .is_some_and(|s| s.engine.set_loop_range(a, b).is_ok()),
            _ => {
                if let Some(stack) = self.native.get() {
                    let _ = stack.engine.set_loop_range(-1.0, -1.0);
                }
                false
            }
        };
        Ok(self.ab_loop.lock().commit_active_mode(native_confirmed))
    }

    /// Sets A–B loop end point (`B`), rejecting `B <= A` cleanly without locking playback clock.
    pub fn set_ab_loop_b(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let pos = position_sec.unwrap_or_else(|| self.clock.lock().position_at(now_epoch_ms()));
        let locale = self.resolved_locale();
        let (a, b) = self.ab_loop.lock().prepare_set_b_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            pos,
            dur,
            locale,
        )?;
        let native_confirmed = self
            .native
            .get()
            .is_some_and(|s| s.engine.set_loop_range(a, b).is_ok());
        Ok(self.ab_loop.lock().commit_active_mode(native_confirmed))
    }

    /// Toggles A–B loop (`Off -> Set A -> Set B -> Clear`).
    pub fn toggle_ab_loop(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let current = self.ab_loop_state();
        if !current.available || current.b.is_some() {
            return self.clear_ab_loop(Some(expected_revision), Some(expected_occurrence_id));
        }
        if current.a.is_none() {
            self.set_ab_loop_a(expected_revision, expected_occurrence_id, position_sec)
        } else {
            self.set_ab_loop_b(expected_revision, expected_occurrence_id, position_sec)
        }
    }

    /// Clears active A–B loop interval and resets native loop range.
    pub fn clear_ab_loop(
        &self,
        expected_revision: Option<u64>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let st = self.ab_loop.lock().clear_fenced_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            self.resolved_locale(),
        )?;
        if let Some(stack) = self.native.get() {
            let _ = stack.engine.set_loop_range(-1.0, -1.0);
        }
        Ok(st)
    }

    /// Cheap change detector for views; reading the catalog itself goes through SQLite.
    pub fn bookmarks_revision(&self) -> u64 { self.bookmarks.revision() }

    /// Observe edits from other controllers without reloading bookmarks or the queue.
    pub fn ab_loop_revision(&self) -> u64 { self.ab_loop.lock().current().revision }

    /// Runs a UI command against the displayed revision. Keep the check and the operation
    /// under the same transport lock, including when the same track occurs twice in the queue.
    pub fn apply_bookmark_command(
        &self, shown: &BookmarkSelection, cmd: BookmarkCommand,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        if self.bookmarks_revision() != shown.revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "书签已变化，请核对当前列表后重试",
                    "Bookmarks changed; verify the current list and retry",
                )
                .into(),
            ));
        }
        // Rename and remove address a bookmark by id; neither depends on a playing track.
        if !matches!(cmd, BookmarkCommand::Rename(..) | BookmarkCommand::Remove(_)) {
            let (entry,_,_) = self.current_entry_with_duration();
            let current = entry.as_ref().map(|e| (e.track_id.as_str(),e.entry_id.as_str()));
            let target = shown.track_id.as_deref().zip(shown.occurrence_id.as_deref());
            if current.is_none() || current != target {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播放条目已变化，请重新选择书签",
                        "Playback item changed; please select the bookmark again",
                    )
                    .into(),
                ));
            }
        }
        match cmd {
            BookmarkCommand::Add(label) => self.add_bookmark_at_current(label.as_deref(),shown.track_id.as_deref(),shown.occurrence_id.as_deref()).map(|_| None),
            BookmarkCommand::Seek(id) => self.jump_to_bookmark(&id,shown.track_id.as_deref(),shown.occurrence_id.as_deref()).map(Some),
            BookmarkCommand::AcceptResume => self.accept_resume_offer().map(Some),
            BookmarkCommand::DismissResume => self.dismiss_resume_offer().map(|_| None),
            BookmarkCommand::Rename(id,label) => self.rename_bookmark(&id,&label).map(|_| None),
            BookmarkCommand::Remove(id) => self.remove_bookmark(&id).map(|_| None),
        }
    }

    /// The library menu prefers a resume mark, then the first mark in position/creation order.
    pub fn preferred_library_bookmark(&self,track:&twilight_db::library::TrackRecord)->CoreResult<Option<PlaybackBookmark>>{
        let items=self.bookmarks.library_items(track,self.resolved_locale())?;
        Ok(items.iter().find(|b|b.kind==BookmarkKind::Resume).cloned().or_else(||items.into_iter().next()))
    }
    pub fn play_library_bookmark(&self,expected:&PlaybackCoordinatorState,view:&twilight_db::library::QueryWindowSnapshot,clicked:&twilight_db::library::TrackRecord,bookmark:&PlaybackBookmark)->CoreResult<PlaybackCoordinatorState>{
        let index=view.rowids.iter().position(|&id|id==clicked.rowid_seq).ok_or_else(||CoreError::NotFound("曲目已不在当前列表中".into()))?;
        self.play_displayed_bookmark(expected,view,&twilight_db::library::QueryFence::library(view.library_revision),index,clicked,bookmark,&std::sync::atomic::AtomicBool::new(false))
    }
    pub fn play_displayed_bookmark(&self,expected:&PlaybackCoordinatorState,view:&twilight_db::library::QueryWindowSnapshot,fence:&twilight_db::library::QueryFence,index:usize,clicked:&twilight_db::library::TrackRecord,bookmark:&PlaybackBookmark,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();
        if view.rowids.get(index)!=Some(&clicked.rowid_seq){return Err(CoreError::Conflict("当前曲目位置已变化".into()))}
        let marks=self.bookmarks.library_items(clicked,self.resolved_locale())?;
        let mark=marks.iter().find(|b|b.id==bookmark.id && b.track_key==bookmark.track_key).ok_or_else(||CoreError::Conflict("书签已变化，请重新打开菜单".into()))?;
        self.check_search_transport(expected,cancel)?;
        let mode=if expected.play_mode==PlaybackOrderMode::Heart{PlaybackOrderMode::Sequential}else{expected.play_mode};
        let order=if mode==PlaybackOrderMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original};
        let queue=twilight_db::queue::create_fenced_view_queue(&self.db,view,fence,Some(index),order,to_queue_play_mode(mode),"library",cancel)?;
        self.bind_queue(&queue.id,mode,true,mark.position_seconds)
    }
    /// Lists bookmarks and long-track resume offer for the active track.
    pub fn bookmarks_state(&self) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks
            .list_for_entry_for(entry.as_ref(), dur, live, pos, self.resolved_locale())
    }

    /// The A–B range and bookmarks for one and the same song, or `None` while a switch holds
    /// the transport. Views poll this from the UI thread, where waiting would freeze the window.
    pub fn try_tools_state(&self) -> Option<(AbLoopState, CoreResult<BookmarksState>)> {
        let _transport = self.transport_serial.try_lock()?;
        Some((self.ab_loop_state(), self.bookmarks_state()))
    }

    /// Adds a manual bookmark at the current playhead for the active track.
    pub fn add_bookmark_at_current(
        &self,
        label: Option<&str>,
        expected_track_id: Option<&str>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<BookmarksState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let Some(entry) = entry else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前没有正在播放的歌曲",
                    "No track is currently playing",
                )
                .into(),
            ));
        };
        if let Some(tid) = expected_track_id
            && entry.track_id != tid
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_TRACK: 当前曲目已变化",
                    "STALE_TRACK: Current track has changed",
                )
                .into(),
            ));
        }
        if let Some(occ) = expected_occurrence_id
            && entry.entry_id != occ
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_OCCURRENCE: 播放条目已变化",
                    "STALE_OCCURRENCE: Playback item has changed",
                )
                .into(),
            ));
        }
        let now = now_epoch_ms();
        let pos = self.clock.lock().position_at(now);
        self.bookmarks
            .add_bookmark_for(&entry, pos, dur, live, label, BookmarkKind::Manual, now, locale)
    }

    /// Renames a stored bookmark by ID.
    pub fn rename_bookmark(&self, bookmark_id: &str, new_label: &str) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let now = now_epoch_ms();
        let pos = self.clock.lock().position_at(now);
        self.bookmarks.rename_bookmark_for(
            bookmark_id,
            new_label,
            entry.as_ref(),
            dur,
            live,
            pos,
            now,
            self.resolved_locale(),
        )
    }

    /// Removes a stored bookmark by ID.
    pub fn remove_bookmark(&self, bookmark_id: &str) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks.remove_bookmark_for(
            bookmark_id,
            entry.as_ref(),
            dur,
            live,
            pos,
            self.resolved_locale(),
        )
    }

    /// Seeks the active occurrence to a saved bookmark's timestamp.
    pub fn jump_to_bookmark(
        &self,
        bookmark_id: &str,
        expected_track_id: Option<&str>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let Some(entry) = entry else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前没有正在播放的歌曲",
                    "No track is currently playing",
                )
                .into(),
            ));
        };
        if live {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "直播流不支持书签跳转",
                    "Bookmark seeking is not supported for live streams",
                )
                .into(),
            ));
        }
        if let Some(tid) = expected_track_id
            && entry.track_id != tid
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_TRACK: 当前曲目已变化",
                    "STALE_TRACK: Current track has changed",
                )
                .into(),
            ));
        }
        if let Some(occ) = expected_occurrence_id
            && entry.entry_id != occ
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_OCCURRENCE: 播放条目已变化",
                    "STALE_OCCURRENCE: Playback item has changed",
                )
                .into(),
            ));
        }
        let pos = self.bookmarks.bookmark_position_for(bookmark_id, &entry, locale)?;
        let result = if self.is_managed_cast(){drop(_transport);self.seek_on_receiver(&entry.entry_id,pos)?}else{self.seek_internal(pos,false)?};
        self.bookmarks.dismiss_offer(Some(&entry.entry_id));
        Ok(result)
    }

    /// Dismisses the long-track resume offer for the active occurrence.
    pub fn dismiss_resume_offer(&self) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        self.bookmarks.dismiss_offer(occ);
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks
            .list_for_entry_for(entry.as_ref(), dur, live, pos, self.resolved_locale())
    }

    /// Jumps to the active occurrence's long-track resume bookmark and dismisses the offer.
    pub fn accept_resume_offer(&self) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        let state = self.bookmarks_state()?;
        let Some(offer) = state.resume_offer else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "当前没有可恢复的续播点",
                    "No resume point is currently available",
                )
                .into(),
            ));
        };
        let result = if self.is_managed_cast(){drop(_transport);self.seek_on_receiver(&offer.occurrence_id,offer.position_seconds)?}else{self.seek_internal(offer.position_seconds,false)?};
        self.bookmarks.dismiss_offer(Some(&offer.occurrence_id));
        Ok(result)
    }
}
