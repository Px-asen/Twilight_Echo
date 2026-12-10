//! Queue row actions keep occurrence identity, transport state and the displayed revision.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueEntryAction {
    Play,
    Remove,
    Duplicate { next: bool },
    MoveBefore(Option<String>),
    MoveBy(i32),
}

impl PlaybackCoordinator {
    /// Capture the chosen occurrence, including its source snapshot, for a row action.
    pub fn queue_entry_fenced(
        &self,
        queue_id: &str,
        revision: i64,
        entry_id: &str,
    ) -> CoreResult<QueueEntryView> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let (index, current_revision) = self.queue_entry_position(entry_id)?;
        let current = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?;
        if current.queue.id != queue_id || current_revision != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放队列已变化，请刷新后重试",
                    "Playback queue changed; refresh and retry",
                )
                .into(),
            ));
        }
        let page = read_queue_page(&self.db, queue_id, index, 1)?;
        if page.queue.revision != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放队列已变化，请刷新后重试",
                    "Playback queue changed; refresh and retry",
                )
                .into(),
            ));
        }
        page.items
            .into_iter()
            .next()
            .filter(|e| e.entry_id == entry_id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "队列条目已移除", "Queue entry has been removed")
                        .into(),
                )
            })
    }

    pub fn edit_queue_entry(
        &self,
        queue_id: &str,
        revision: i64,
        entry_id: &str,
        action: QueueEntryAction,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let entry = self.queue_entry_fenced(queue_id, revision, entry_id)?;
        if action == QueueEntryAction::Play {
            return self.jump_to_queue_entry(entry_id, true);
        }
        if action == QueueEntryAction::Remove {
            return self.remove_queue_entry(entry_id);
        }
        let old = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?;
        let previous = old.current.as_ref().map(|e| e.entry_id.clone());
        let edit = match action {
            QueueEntryAction::Play | QueueEntryAction::Remove => unreachable!("handled before structural edit"),
            QueueEntryAction::Duplicate { next } => LibraryQueueEdit::Insert {
                items: vec![QueueInsertItem {
                    track_id: entry.track_id,
                    snapshot_json: entry.snapshot_json,
                }],
                before_entry_id: None,
                after_entry_id: if next { previous.clone() } else { None },
                preserve_duplicates: true,
                is_extension: false,
            },
            QueueEntryAction::MoveBefore(before_entry_id) => LibraryQueueEdit::Move {
                entry_id: entry_id.into(),
                before_entry_id,
            },
            QueueEntryAction::MoveBy(direction) => {
                if !matches!(direction, -1 | 1) {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "无效的队列移动方向",
                        "Invalid queue move direction",
                    )));
                }
                let (index, _) = self.queue_entry_position(entry_id)?;
                if (direction < 0 && index == 0) || (direction > 0 && index + 1 >= old.queue.total)
                {
                    return Ok(self.state_with_window(Some(old)));
                }
                let anchor_index = if direction < 0 { index - 1 } else { index + 2 };
                let before_entry_id = if anchor_index < old.queue.total {
                    read_queue_page(&self.db, queue_id, anchor_index, 1)?
                        .items
                        .first()
                        .map(|e| e.entry_id.clone())
                } else {
                    None
                };
                LibraryQueueEdit::Move {
                    entry_id: entry_id.into(),
                    before_entry_id,
                }
            }
        };
        let window = {
            let mut guard = self.maintainer.lock();
            let maintainer = guard
                .as_mut()
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                    )
                })?;
            edit_library_queue(&self.db, queue_id, revision, edit)?;
            maintainer.rebind_window(&self.db)?.clone()
        };
        self.adopt_queue_edit(previous.as_deref(), window)
    }
}
