//! A personalized station may extend only the queue that it started. The database
//! checks membership by track identity inside the same revision-fenced transaction.
use super::{CoreError, CoreResult, LibraryQueueEdit, PlaybackCoordinator, QueueInsertItem};
impl PlaybackCoordinator {
    pub(crate) fn extend_discovery_station(
        &self,
        id: &str,
        items: Vec<QueueInsertItem>,
    ) -> CoreResult<usize> {
        let locale = self.resolved_locale();
        let _lane = self.transport_serial.lock();
        let mut maint = self.maintainer.lock();
        let m = maint
            .as_mut()
            .filter(|m| m.queue_id() == id)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "播放队列已切换", "Playback queue has switched")
                        .into(),
                )
            })?;
        let previous = m
            .current_window()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "电台队列已关闭", "Station queue is closed").into(),
                )
            })?
            .queue
            .clone();
        if items.is_empty() {
            return Ok(0);
        }
        let updated = twilight_db::queue::edit_library_queue(
            &self.db,
            id,
            previous.revision,
            LibraryQueueEdit::Insert {
                items,
                before_entry_id: None,
                after_entry_id: None,
                preserve_duplicates: false,
                is_extension: true,
            },
        )?;
        if updated.queue.revision != previous.revision {
            m.rebind_window(&self.db)?;
        }
        Ok(updated.queue.total.saturating_sub(previous.total))
    }
}
