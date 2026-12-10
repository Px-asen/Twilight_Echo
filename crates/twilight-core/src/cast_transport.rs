//! Commands and 1 Hz receiver observations share the Cast lane. The SQLite occurrence,
//! not a track title or URL, owns each sample and each natural-end transition.
use super::*;
use crate::playback::PlaybackTransportState as Transport;
use std::time::Duration;
use twilight_bridge::{CastDeviceInfo, CastProtocol, PlayerRemoteCommand as Remote};
#[derive(Clone, Copy)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Seek(f64),
    Next(bool),
    Previous(bool),
    End,
}
#[derive(Clone)]
pub(crate) struct Sample {
    pub state: Transport,
    pub position: f64,
    pub duration: f64,
    pub ended: bool,
}
#[derive(Default)]
pub(super) struct State {
    pub selected: Option<(String, CastDeviceInfo)>,
    pub last: Option<Sample>,
    pub fault: Option<String>,
}
impl State {
    pub fn selected(id: &str, d: CastDeviceInfo) -> Self {
        Self {
            selected: Some((id.into(), d)),
            ..Default::default()
        }
    }
}
impl TwilightRuntime {
    /// Serialize platform gestures in arrival order; report the receiver's result, not an optimistic local state.
    pub fn submit_managed_cast(
        &self,
        cmd: Command,
        done: impl FnOnce(CoreResult<()>) + Send + 'static,
    ) -> bool {
        if !self.app.playback().is_managed_cast() {
            return false;
        }
        let session = self.cast_user_epoch.load(Ordering::Acquire);
        let sender = self.cast_jobs.get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Job>();
            let weak = self.weak.clone();
            self.cast_io.spawn(async move {
                while let Some(Job { session, cmd, done }) = rx.recv().await {
                    let Some(rt) = weak.upgrade() else { break };
                    if session != rt.cast_user_epoch.load(Ordering::Acquire) {
                        done(Err(CoreError::Conflict(
                            crate::i18n::pick(
                                rt.app().resolved_locale(),
                                "投送设备已更换",
                                "Cast device changed",
                            )
                            .into(),
                        )))
                    } else {
                        done(rt.cast_command_async(cmd).await)
                    }
                }
            });
            tx
        });
        if let Err(e) = sender.send(Job {
            session,
            cmd,
            done: Box::new(done),
        }) {
            (e.0.done)(Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "投送工作线程已退出",
                    "Cast worker thread exited",
                )
                .into(),
            )))
        }
        true
    }

    pub fn cast_target_label(&self) -> Option<String> {
        self.zones
            .cast_clock
            .lock()
            .selected
            .as_ref()
            .map(|(_, d)| d.friendly_name.clone())
    }
    pub fn cast_transport_error(&self) -> Option<String> {
        self.zones.cast_clock.lock().fault.clone()
    }
    pub(crate) fn seek_cast_at(self: &Arc<Self>, id: String, p: f64) -> CoreResult<()> {
        let rt = self.clone();
        let wait = || {
            self.cast_io
                .run_blocking(async move { rt.cast_command_at(Command::Seek(p), Some(id)).await })
        };
        (if tokio::runtime::Handle::try_current()
            .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
        {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        })
        .ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "投送工作线程已退出",
                    "Cast worker thread exited",
                )
                .into(),
            )
        })?
    }
    pub(crate) fn sync_cast_command(self: &Arc<Self>, cmd: Command) -> CoreResult<()> {
        let rt = self.clone();
        let wait = || {
            self.cast_io
                .run_blocking(async move { rt.cast_command_async(cmd).await })
        };
        let result = if tokio::runtime::Handle::try_current()
            .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
        {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        };
        result.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "投送工作线程已结束",
                    "Cast worker thread finished",
                )
                .into(),
            )
        })?
    }
    pub(super) async fn managed_cast_transport(&self, cmd: &Remote) -> CoreResult<bool> {
        if !self.app.playback().is_managed_cast() {
            return Ok(false);
        }
        let c = match cmd {
            Remote::Play => Command::Play,
            Remote::Pause => Command::Pause,
            Remote::PlayPause => Command::Toggle,
            Remote::Seek { position_seconds } => Command::Seek(*position_seconds),
            Remote::Previous => Command::Previous(true),
            Remote::Next => Command::Next(true),
            _ => return Ok(false),
        };
        self.weak
            .upgrade()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "播放器已退出",
                        "Player exited",
                    )
                    .into(),
                )
            })?
            .cast_command_async(c)
            .await?;
        Ok(true)
    }
    pub(super) async fn cast_command_async(self: &Arc<Self>, cmd: Command) -> CoreResult<()> {
        self.cast_command_at(cmd, None).await
    }
    async fn cast_command_at(
        self: &Arc<Self>,
        cmd: Command,
        expected: Option<String>,
    ) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        if matches!(cmd, Command::End) {
            return self.disconnect_cast().await;
        }
        let _lane = self.zones.cast_lane.lock().await;
        let (id, dev) = self
            .zones
            .cast_clock
            .lock()
            .selected
            .clone()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "投送会话已更换", "Cast session changed").into(),
                )
            })?;
        if expected.as_ref().is_some_and(|k| k != &id)
            || self
                .app
                .playback()
                .snapshot()
                .window
                .and_then(|w| w.current)
                .is_none_or(|v| v.entry_id != id)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "投送项目已变化，请重新选择",
                    "Cast item changed; please re-select",
                )
                .into(),
            ));
        }
        let result = self.cast_command_locked(&id, &dev, cmd).await;
        if let Err(e) = &result {
            if matches!(
                cmd,
                Command::Play | Command::Pause | Command::Toggle | Command::Seek(_)
            ) && self
                .zones
                .cast_lease
                .lock()
                .as_ref()
                .is_some_and(|l| l.ready)
            {
                // A control/observation failure cannot be treated as a PAUSE ACK. The
                // original session explicitly stops the receiver. Keep the lease if even that fails.
                if let Err(stop) = self
                    .stop_selected_media(&id, &dev, Transport::Idle, false)
                    .await
                {
                    let message = CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("投送操作失败：{e}；无法确认设备已停止：{stop}")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Cast operation failed: {e}; unable to confirm device stopped: {stop}")
                        }
                    });
                    self.note_cast_fault(&message);
                    return Err(message);
                }
            }
            self.note_cast_fault(e);
        }
        self.refresh_remote_snapshot().await;
        result
    }
    async fn stop_selected_media(
        &self,
        id: &str,
        dev: &CastDeviceInfo,
        transport: Transport,
        rewind: bool,
    ) -> CoreResult<()> {
        let mut sample = self.zones.cast_clock.lock().last.clone().unwrap_or(Sample {
            state: Transport::Paused,
            position: 0.,
            duration: 0.,
            ended: false,
        });
        let zone = self.zones.active_zone();
        self.zones.release_cast_outputs(true).await?;
        *self.zones.active_zone.write() = zone;
        self.zones.cast_selected_only.store(true, Ordering::Release);
        let _ = dev;
        if rewind {
            sample.position = 0.
        }
        sample.state = transport;
        sample.ended = false;
        self.accept_receiver_sample(id, &sample);
        Ok(())
    }
    fn note_cast_fault(&self, e: &CoreError) {
        self.zones.cast_clock.lock().fault = Some(e.to_string());
    }
    async fn cast_command_locked(
        self: &Arc<Self>,
        id: &str,
        d: &CastDeviceInfo,
        cmd: Command,
    ) -> CoreResult<()> {
        if self.zones.cast_lease.lock().is_none() && matches!(cmd, Command::Play | Command::Toggle)
        {
            let c = self.app.playback().snapshot().clock;
            let pos = if c.state == Transport::Ended {
                0.
            } else {
                c.position
            };
            return self
                .cast_load_locked(
                    d.clone(),
                    id,
                    self.zones.next_cast_intent(),
                    Some(pos),
                    true,
                )
                .await
                .map(|_| ());
        }
        let ready=self
            .zones
            .cast_lease
            .lock()
            .as_ref()
            .is_some_and(|l| l.ready);
        let chrome_step=matches!(d.protocol,CastProtocol::Chromecast)&&matches!(cmd,Command::Next(_)|Command::Previous(_));
        if !ready && !chrome_step {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "接收端尚未确认载入，请先停止或重试",
                    "Receiver has not confirmed loading yet; please stop or retry first",
                )
                .into(),
            ));
        }
        let before = match cmd {
            Command::Toggle | Command::Next(_) | Command::Previous(_) if ready => {
                Some(self.cast_sample(d).await?)
            }
            _ => None,
        };
        if let Some(s) = &before {
            self.accept_receiver_sample(id, s);
        }
        let chosen = match cmd {
            Command::Toggle
                if before
                    .as_ref()
                    .is_some_and(|x| x.state == Transport::Playing) =>
            {
                Command::Pause
            }
            Command::Toggle => Command::Play,
            Command::Previous(_)
                if self
                    .app
                    .playback()
                    .cast_previous_restarts(before.as_ref().map_or(0.,|s|s.position)) =>
            {
                Command::Seek(0.)
            }
            c => c,
        };
        if let Command::Next(auto) | Command::Previous(auto) = chosen {
            let direction = if matches!(chosen, Command::Next(_)) {
                1
            } else {
                -1
            };
            if chrome_step {
                let pending=self.app.playback().preview_chrome_step(direction)?;let target=pending.target.entry_id.clone();
                return self.cast_load_staged(d.clone(),&target,self.zones.next_cast_intent(),Some(0.),auto,Some(pending)).await.map(|_|());
            }
            let next = self
                .app
                .playback()
                .cast_step(direction)?
                .window
                .and_then(|w| w.current)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            self.app.resolved_locale(),
                            "队列没有可投送的下一项",
                            "No next item in queue to cast",
                        )
                        .into(),
                    )
                })?;
            return self
                .cast_load_locked(
                    d.clone(),
                    &next.entry_id,
                    self.zones.next_cast_intent(),
                    Some(0.),
                    auto,
                )
                .await
                .map(|_| ());
        }
        if let Command::Seek(p) = chosen
            && (!p.is_finite() || p < 0.)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.app.resolved_locale(),
                "投送位置无效",
                "Invalid cast position",
            )));
        }
        match d.protocol {
            CastProtocol::Dlna => {
                let dlna = &self.zones.dlna;
                match chosen {
                    Command::Play => dlna.play(d).await?,
                    Command::Pause => dlna.pause(d).await?,
                    Command::Seek(p) => dlna.seek(d, p).await?,
                    _ => unreachable!(),
                }
            }
            CastProtocol::Chromecast => {
                let slot = self.zones.chromecast.lock().await;
                let c = slot
                    .as_ref()
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                self.app.resolved_locale(),
                                "Chromecast 会话已结束",
                                "Chromecast session has ended",
                            )
                            .into(),
                        )
                    })?;
                match chosen {
                    Command::Play => {
                        c.play().await?;
                    }
                    Command::Pause => {
                        c.pause().await?;
                    }
                    Command::Seek(p) => {
                        c.seek(p).await?;
                    }
                    _ => unreachable!(),
                }
            }
        }
        let acknowledged = self.cast_sample(d).await?;
        self.accept_receiver_sample(id, &acknowledged);
        Ok(())
    }
    pub(super) async fn cast_sample(&self, d: &CastDeviceInfo) -> CoreResult<Sample> {
        let locale = self.app.resolved_locale();
        match d.protocol {
            CastProtocol::Dlna => {
                let s = self.zones.dlna.get_playback_state(d).await?;
                Ok(Sample {
                    state: match s.state.as_str() {
                        "PLAYING" => Transport::Playing,
                        "TRANSITIONING" => Transport::Loading,
                        "PAUSED_PLAYBACK" => Transport::Paused,
                        _ => Transport::Idle,
                    },
                    position: s.position_seconds,
                    duration: s.duration_seconds,
                    ended: s.ended,
                })
            }
            CastProtocol::Chromecast => {
                let slot = self.zones.chromecast.lock().await;
                let c = slot
                    .as_ref()
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "Chromecast 会话已结束",
                                "Chromecast session has ended",
                            )
                            .into(),
                        )
                    })?;
                let s = c.get_status().await?;
                let m = s["status"]
                    .get(0)
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "Chromecast 未报告媒体状态",
                                "Chromecast did not report media status",
                            )
                            .into(),
                        )
                    })?;
                Ok(Sample {
                    state: match m["playerState"].as_str() {
                        Some("PLAYING") => Transport::Playing,
                        Some("BUFFERING") => Transport::Loading,
                        Some("PAUSED") => Transport::Paused,
                        _ => Transport::Idle,
                    },
                    position: m["currentTime"].as_f64().unwrap_or(0.),
                    duration: m["media"]["duration"].as_f64().unwrap_or(0.),
                    ended: m["idleReason"] == "FINISHED",
                })
            }
        }
    }
    pub(super) fn accept_receiver_sample(&self, id: &str, s: &Sample) {
        if self.app.playback().accept_cast(id, s) {
            let mut state = self.zones.cast_clock.lock();
            state.last = Some(s.clone());
            state.fault = None;
        }
    }
    pub(super) fn start_cast_observer(self: &Arc<Self>, generation: u64) {
        let weak = Arc::downgrade(self);
        let pb = self.app.playback().clone();
        let mut changes = self.zones.cast_generation.subscribe();
        self.cast_io.spawn(async move{
            loop{
                tokio::select!{_=tokio::time::sleep(Duration::from_secs(1))=>{},_=pb.cast_route.wake.notified()=>{},_=changes.changed()=>{}}
                let Some(rt)=weak.upgrade()else{break};let _lane=rt.zones.cast_lane.lock().await;
                if *rt.zones.cast_generation.borrow()!=generation || !pb.is_managed_cast(){break}
                if rt.zones.cast_clock.lock().fault.is_some(){continue}
                if let Err(e)=rt.observe_cast_locked(generation).await{
                    let selected=rt.zones.cast_clock.lock().selected.clone();
                    if rt.zones.cast_lease.lock().as_ref().is_some_and(|l|l.ready)&&let Some((id,dev))=selected{
                        if let Err(stop)=rt.stop_selected_media(&id,&dev,Transport::Idle,false).await{rt.note_cast_fault(&CoreError::Conflict(match rt.app().resolved_locale(){crate::i18n::AppLocale::ZhCn=>format!("读取投送状态失败：{e}；无法确认停止：{stop}"),crate::i18n::AppLocale::EnUs=>format!("Failed to read cast state: {e}; unable to confirm stop: {stop}")}));continue}
                    }
                    rt.note_cast_fault(&e);
                }
                rt.refresh_remote_snapshot().await;
            }
        });
    }
    async fn observe_cast_locked(self: &Arc<Self>, generation: u64) -> CoreResult<()> {
        let (id, d, previous) = {
            let s = self.zones.cast_clock.lock();
            let Some((id, d)) = s.selected.clone() else {
                return Ok(());
            };
            (id, d, s.last.clone())
        };
        if !self
            .zones
            .cast_lease
            .lock()
            .as_ref()
            .is_some_and(|l| l.ready)
        {
            return Ok(());
        }
        let pb = self.app.playback();
        let pending = pb.cast_route.pending.lock().take();
        let current = pb.snapshot().window.and_then(|w| w.current);
        if current.is_none() {
            return self
                .stop_selected_media(&id, &d, Transport::Idle, true)
                .await;
        }
        if let Some(entry) = current.as_ref().filter(|e| e.entry_id != id) {
            let (auto, pos) = pending
                .filter(|(k, _, _)| *k == entry.entry_id)
                .map(|(_, a, p)| (a, p))
                .unwrap_or((false, 0.));
            return self
                .cast_load_locked(
                    d,
                    &entry.entry_id,
                    self.zones.next_cast_intent(),
                    Some(pos),
                    auto,
                )
                .await
                .map(|_| ());
        }
        let sample = self.cast_sample(&d).await?;
        if *self.zones.cast_generation.borrow() != generation {
            return Ok(());
        }
        let duration = if sample.duration > 0. {
            sample.duration
        } else {
            pb.snapshot().clock.duration
        };
        let ended = sample.ended
            && previous.as_ref().is_some_and(|v| {
                v.state == Transport::Playing
                    && duration > 0.
                    && v.position.max(sample.position) >= duration - 2.
            });
        self.accept_receiver_sample(&id, &sample);
        if ended {
            let (next, terminal) = pb.on_track_ended()?;
            if terminal {
                let mut s = sample;
                s.position = duration;
                self.accept_receiver_sample(&id, &s);
                return self
                    .stop_selected_media(&id, &d, Transport::Idle, true)
                    .await;
            }
            if let Some(next) = next.window.and_then(|w| w.current) {
                self.cast_load_locked(
                    d,
                    &next.entry_id,
                    self.zones.next_cast_intent(),
                    Some(0.),
                    true,
                )
                .await?;
            }
        }
        Ok(())
    }
}

pub(super) struct Job {
    session: u64,
    cmd: Command,
    done: Box<dyn FnOnce(CoreResult<()>) + Send>,
}

#[cfg(test)]
#[path="chromecast_confirmed_test.rs"]mod chromecast_confirmed_test;
