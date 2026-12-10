//! Receiver-confirmed projection for the same playback coordinator used by the main bar,
//! system media keys and remote clients. No native decoder is started while a target owns it.
use super::*;
use crate::hub::cast_transport::{Command, Sample};
use std::sync::atomic::AtomicBool;
#[derive(Default)]
pub(crate) struct Route {
    pub owner: OnceLock<std::sync::Weak<crate::TwilightRuntime>>,
    active: AtomicBool,
    confirmed: Mutex<Option<(String, PlaybackClockSnapshot)>>,
    pub pending: Mutex<Option<(String, bool, f64)>>,
    pub wake: tokio::sync::Notify,
}
/// Fence a receiver load to a concrete queue revision and occurrence before issuing LOAD.
pub(crate) struct ChromeStep{pub queue:String,pub revision:i64,pub anchor:String,pub target:QueueEntryView}
impl PlaybackCoordinator {
    pub fn is_managed_cast(&self) -> bool {
        self.cast_route.active.load(Ordering::Acquire)
    }
    pub(super) fn cast_command(
        &self,
        cmd: Command,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        if !self.is_managed_cast() {
            return Ok(None);
        }
        let locale = self.resolved_locale();
        let rt = self
            .cast_route
            .owner
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "投送会话已退出", "Cast session has exited").into(),
                )
            })?;
        if self.transport_serial.is_owned_by_current_thread() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请在当前播放事务结束后操作投送设备",
                    "Operate the cast device after the current playback operation completes",
                )
                .into(),
            ));
        }
        rt.sync_cast_command(cmd)?;
        Ok(Some(self.snapshot()))
    }
    pub(super) fn seek_on_receiver(
        &self,
        id: &str,
        p: f64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let rt = self
            .cast_route
            .owner
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "投送会话已退出",
                        "Cast session has exited",
                    )
                    .into(),
                )
            })?;
        rt.seek_cast_at(id.to_owned(), p)?;
        Ok(self.snapshot())
    }
    pub(crate) fn cast_claim(&self, id: &str) {
        let _l = self.transport_serial.lock();
        self.cast_route.active.store(true, Ordering::Release);
        let mut c = self.clock.lock().snapshot().clone();
        c.state = PlaybackTransportState::Paused;
        *self.cast_route.confirmed.lock() = Some((id.to_owned(), c));
        self.native_window.lock().take();
        self.cast_route.pending.lock().take();
    }
    pub(crate) fn accept_cast(&self, id: &str, s: &Sample) -> bool {
        let _l = self.transport_serial.lock();
        if !self.is_managed_cast() {
            return false;
        }
        let Some(cur) = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window())
            .and_then(|w| w.current.clone())
            .filter(|e| e.entry_id == id)
        else {
            return false;
        };
        let now = now_epoch_ms();
        let mut c = self.clock.lock();
        let duration = if s.duration > 0. {
            s.duration
        } else {
            entry_duration_seconds(&cur)
        };
        c.current.track_id = cur.track_id.clone();
        c.current.position = s
            .position
            .clamp(0., if duration > 0. { duration } else { f64::MAX });
        c.current.duration = duration.max(0.);
        c.current.state = s.state;
        c.current.source = PlaybackSampleSource::Receiver;
        c.current.sampled_at_ms = now;
        c.current.revision += 1;
        c.current.needs_resync = false;
        c.anchor_position = c.current.position;
        c.anchor_at_ms = now;
        c.last_observed_position = c.current.position;
        c.last_progress_at_ms = now;
        c.transition_at_ms = None;
        let confirmed = c.snapshot().clone();
        drop(c);
        let prev = self
            .cast_route
            .confirmed
            .lock()
            .replace((id.into(), confirmed));
        let was = prev
            .as_ref()
            .is_some_and(|(k, v)| k == id && v.state == PlaybackTransportState::Playing);
        if s.state == PlaybackTransportState::Playing && !was {
            self.record_played_entry(&cur, *self.play_mode.read(), now);
            self.resume_listening_session(&cur, now);
        }
        if s.state != PlaybackTransportState::Playing && was {
            self.pause_listening_session(now);
        }
        true
    }
    pub(crate) fn cast_release(&self) {
        let _l = self.transport_serial.lock();
        if !self.cast_route.active.swap(false, Ordering::AcqRel) {
            return;
        }
        let pos = self
            .cast_route
            .confirmed
            .lock()
            .take()
            .map(|(_, v)| v.position)
            .unwrap_or(0.);
        self.cast_route.pending.lock().take();
        let now = now_epoch_ms();
        self.pause_listening_session(now);
        let mut c = self.clock.lock();
        c.seek(pos, Some(PlaybackTransportState::Paused), now);
        drop(c);
        self.native_window.lock().take();
        self.cast_route.wake.notify_one();
    }
    pub(crate) fn preview_chrome_step(&self,delta:i32)->CoreResult<ChromeStep>{
        let locale = self.resolved_locale();
        let _lane=self.transport_serial.lock();
        let mut bound=self.maintainer.lock();
        let w=bound.as_mut().ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "没有活动队列", "No active queue").into()))?.rebind_window(&self.db)?;
        let cur=w.current.as_ref().ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "播放项目已变化", "Playback item has changed").into()))?;
        let wrap=matches!(*self.play_mode.read(),PlaybackOrderMode::ListLoop|PlaybackOrderMode::Shuffle);
        let target=if self.is_automatic_queue(&w.queue.id){
            self.find_eligible_automatic_entry(&w.queue,delta,wrap,100)?
        }else{
            let next=cur.position as i64+i64::from(delta);
            let count=w.queue.total as i64;
            let ix=if wrap{next.rem_euclid(count)}else{next.clamp(0,count-1)};
            twilight_db::queue::read_queue_page(&self.db,&w.queue.id,ix as usize,1)?.items.into_iter().next()
        }.ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "队列没有可投送的相邻项目", "No adjacent castable item in queue").into()))?;
        Ok(ChromeStep{queue:w.queue.id.clone(),revision:w.queue.revision,anchor:cur.entry_id.clone(),target})
    }
    pub(crate) fn commit_chrome_step(&self,step:&ChromeStep)->CoreResult<()>{
        let locale = self.resolved_locale();
        let _lane=self.transport_serial.lock();
        let mut bound=self.maintainer.lock();
        let m=bound.as_mut().ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "播放队列已关闭", "Playback queue is closed").into()))?;
        let before=m.rebind_window(&self.db)?;
        if before.queue.id!=step.queue || before.queue.revision!=step.revision || !before.current.as_ref().is_some_and(|e|e.entry_id==step.anchor){return Err(CoreError::Conflict(crate::i18n::pick(locale, "接收端载入期间队列已变化", "Queue changed while receiver was loading").into()))}
        edit_library_queue(&self.db,&step.queue,step.revision,LibraryQueueEdit::Select{entry_id:step.target.entry_id.clone()})?;
        m.rebind_window(&self.db)?;
        drop(bound);
        let now=now_epoch_ms();self.finish_listening_session(now,false);
        let dur=entry_duration_seconds(&step.target);self.reset_ab_loop_for_entry(Some(&step.target),Some(dur));
        self.clock.lock().begin(PlaybackClockTransition{track_id:step.target.track_id.clone(),position:0.,duration:Some(dur),rate:Some(1.),state:Some(PlaybackTransportState::Paused)},now);
        Ok(())
    }
    pub(crate) fn cast_step(&self, delta: i32) -> CoreResult<PlaybackCoordinatorState> {
        let _l = self.transport_serial.lock();
        self.step_queue(delta, false)
    }
    pub(crate) fn cast_previous_restarts(&self, p: f64) -> bool {
        *self.previous_action.read() == PreviousButtonAction::Restart
            && p > PREVIOUS_RESTART_THRESHOLD_SECONDS
    }
    pub(super) fn cast_projection(
        &self,
        win: &Option<QueuePlaybackWindow>,
    ) -> PlaybackClockSnapshot {
        let mut c = self.clock.lock().snapshot().clone();
        if !self.is_managed_cast() || win.as_ref().is_none_or(|w| w.current.is_none()) {
            return c;
        }
        if let Some((_, v)) = self.cast_route.confirmed.lock().as_ref().filter(|(id, _)| {
            win.as_ref()
                .and_then(|w| w.current.as_ref())
                .is_some_and(|e| e.entry_id == *id)
        }) {
            return v.clone();
        }
        c.state = PlaybackTransportState::Loading;
        c.position = 0.;
        c
    }
}
