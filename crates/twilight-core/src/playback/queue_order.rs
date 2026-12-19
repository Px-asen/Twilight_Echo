use super::*;

impl PlaybackCoordinator {
    pub(super) fn is_automatic_queue(&self, queue_id: &str) -> bool {
        self.db
            .read(|c| {
                let row: Option<(String, Option<String>)> = c
                    .query_row(
                        "SELECT source_kind, json_extract(source_meta_json, '$.personalized.key') FROM queues WHERE id = ?1",
                        params![queue_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                Ok(row.is_some_and(|(kind, key)| {
                    kind == "streaming"
                        && matches!(key.as_deref(), Some("fm" | "radar" | "heart"))
                }))
            })
            .unwrap_or(false)
    }

    pub(super) fn preferences_revision(&self) -> (i64, i64, i64) {
        self.db
            .read(|c| {
                let meta_rev: i64 = c
                    .query_row(
                        "SELECT COALESCE(MAX(revision), 0) FROM browse_revisions WHERE scope IN ('metadata', 'preferences')",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or(0);
                let (ban_count, ban_rev): (i64, i64) = c
                    .query_row(
                        "SELECT COUNT(*), COALESCE(MAX(revision), 0) FROM personal_preference_values WHERE state = 'ban'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or((0, 0));
                Ok((meta_rev, ban_count, ban_rev))
            })
            .unwrap_or((0, 0, 0))
    }

    fn filter_automatic_entries(&self, entries: &[QueueEntryView]) -> CoreResult<Vec<bool>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = vec![true; entries.len()];
        let mut local_indices = Vec::new();
        let mut local_ids = Vec::new();
        let mut snap_indices = Vec::new();
        let mut snap_values = Vec::new();

        for (idx, entry) in entries.iter().enumerate() {
            if entry.track.is_some() || entry.snapshot_json.is_none() {
                local_indices.push(idx);
                local_ids.push(entry.track_id.clone());
            } else if let Some(raw) = entry.snapshot_json.as_deref() {
                if let Ok(mut val) = serde_json::from_str::<serde_json::Value>(raw) {
                    if !val.get("id").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty())
                        && let Some(obj) = val.as_object_mut()
                    {
                        obj.insert("id".into(), serde_json::Value::String(entry.track_id.clone()));
                    }
                    snap_indices.push(idx);
                    snap_values.push(val);
                } else {
                    local_indices.push(idx);
                    local_ids.push(entry.track_id.clone());
                }
            }
        }

        for (chunk_idx, chunk_ids) in local_indices.chunks(200).zip(local_ids.chunks(200)) {
            match self
                .db
                .read(|c| twilight_db::music_preferences::automatic_eligibility_for_local_ids(c, chunk_ids))
            {
                Ok(mask) => {
                    for (i, allowed) in chunk_idx.iter().zip(mask) {
                        results[*i] = allowed;
                    }
                }
                Err(twilight_db::DbError::NotFound(_)) => {
                    for (i, single_id) in chunk_idx.iter().zip(chunk_ids.iter()) {
                        let allowed = self.db.read(|c| {
                            match twilight_db::music_preferences::automatic_eligibility_for_local_ids(
                                c,
                                std::slice::from_ref(single_id),
                            ) {
                                Ok(v) => Ok(v.into_iter().next().unwrap_or(false)),
                                Err(twilight_db::DbError::NotFound(_)) => Ok(false),
                                Err(e) => Err(e),
                            }
                        })?;
                        results[*i] = allowed;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }

        for (chunk_idx, chunk_vals) in snap_indices.chunks(200).zip(snap_values.chunks(200)) {
            let mask = twilight_db::music_preferences::automatic_eligibility(&self.db, chunk_vals)?;
            for (i, allowed) in chunk_idx.iter().zip(mask) {
                results[*i] = allowed;
            }
        }

        Ok(results)
    }

    pub(super) fn is_entry_automatically_eligible(&self, entry: &QueueEntryView) -> CoreResult<bool> {
        Ok(self
            .filter_automatic_entries(std::slice::from_ref(entry))?
            .into_iter()
            .next()
            .unwrap_or(true))
    }

    pub(super) fn find_eligible_automatic_entry(
        &self,
        queue: &twilight_db::queue::LibraryQueueSnapshot,
        direction: i32,
        wrap: bool,
        _budget: usize,
    ) -> CoreResult<Option<QueueEntryView>> {
        const PAGE_SIZE: usize = 200;
        let total = queue.total;
        if total == 0 {
            return Ok(None);
        }
        let anchor = queue.index;
        let mut visited = std::collections::HashSet::new();

        let scan_forward_range = |start: usize, end: usize, visited: &mut std::collections::HashSet<usize>| -> CoreResult<Option<QueueEntryView>> {
            let mut offset = start;
            while offset < end {
                let take = (end - offset).min(PAGE_SIZE);
                let page = read_queue_page(&self.db, &queue.id, offset, take)?;
                if page.items.is_empty() {
                    break;
                }
                let mut batch = Vec::with_capacity(page.items.len());
                for (i, entry) in page.items.into_iter().enumerate() {
                    if visited.insert(offset + i) {
                        batch.push(entry);
                    }
                }
                if !batch.is_empty() {
                    let mask = self.filter_automatic_entries(&batch)?;
                    if let Some(found) = batch.into_iter().zip(mask).find_map(|(e, ok)| ok.then_some(e)) {
                        return Ok(Some(found));
                    }
                }
                offset += take;
            }
            Ok(None)
        };

        let scan_backward_range = |start: usize, end: usize, visited: &mut std::collections::HashSet<usize>| -> CoreResult<Option<QueueEntryView>> {
            let mut cursor_end = end;
            while cursor_end > start {
                let take = (cursor_end - start).min(PAGE_SIZE);
                let page_start = cursor_end - take;
                let page = read_queue_page(&self.db, &queue.id, page_start, take)?;
                if page.items.is_empty() {
                    break;
                }
                let mut batch = Vec::with_capacity(page.items.len());
                for (i, entry) in page.items.into_iter().enumerate().rev() {
                    if visited.insert(page_start + i) {
                        batch.push(entry);
                    }
                }
                if !batch.is_empty() {
                    let mask = self.filter_automatic_entries(&batch)?;
                    if let Some(found) = batch.into_iter().zip(mask).find_map(|(e, ok)| ok.then_some(e)) {
                        return Ok(Some(found));
                    }
                }
                cursor_end = page_start;
            }
            Ok(None)
        };

        if direction >= 0 {
            let after_start = if anchor < 0 { 0 } else { (anchor as usize) + 1 };
            if after_start < total
                && let Some(found) = scan_forward_range(after_start, total, &mut visited)?
            {
                return Ok(Some(found));
            }
            if wrap && anchor > 0 {
                let wrap_end = (anchor as usize).min(total);
                if let Some(found) = scan_forward_range(0, wrap_end, &mut visited)? {
                    return Ok(Some(found));
                }
            }
        } else {
            let cur_pos = if anchor < 0 { total } else { (anchor as usize).min(total) };
            if cur_pos > 0
                && let Some(found) = scan_backward_range(0, cur_pos, &mut visited)?
            {
                return Ok(Some(found));
            }
            if wrap && cur_pos + 1 < total
                && let Some(found) = scan_backward_range(cur_pos + 1, total, &mut visited)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    pub(super) fn step_queue(&self, direction: i32, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        let mode = *self.play_mode.read();
        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let win = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok(self.state_with_window(None));
            };
            let cur_snap = maint.rebind_window(&self.db)?.queue.clone();
            if self.is_automatic_queue(&cur_snap.id) {
                let target = self
                    .find_eligible_automatic_entry(&cur_snap, direction, wrap, 100)?
                    .ok_or_else(|| {
                        CoreError::NotFound(
                            crate::i18n::pick(
                                self.resolved_locale(),
                                "当前自动播放队列中暂无可用歌曲",
                                "No available tracks in the current autoplay queue",
                            )
                            .into(),
                        )
                    })?;
                let _ = edit_library_queue(
                    &self.db,
                    maint.queue_id(),
                    cur_snap.revision,
                    LibraryQueueEdit::Select {
                        entry_id: target.entry_id,
                    },
                )?;
            } else {
                let _ = edit_library_queue(
                    &self.db,
                    maint.queue_id(),
                    cur_snap.revision,
                    LibraryQueueEdit::Step { direction, wrap },
                )?;
            }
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

    // Newly bound entries stay paused until sync succeeds. History requires a playing
    // clock and, when attached, a playing decoder. Cast has its own acknowledgement.
    pub(super) fn confirm_queue_start(&self, current: &QueueEntryView, mode: PlaybackOrderMode) {
        let now = now_epoch_ms();
        self.clock.lock().set_transport(PlaybackTransportState::Playing, None, now);
        if !self.is_managed_cast() {
            self.record_played_entry(current, mode, now);
        }
        self.start_listening_session(current, now, true);
    }
}
