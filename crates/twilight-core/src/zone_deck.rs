//! A bridge zone owns its source decoder. It cannot open the desktop output or reuse
//! a different zone's sender. The stream's clock follows frames consumed downstream.
use super::*;
use tokio::{sync::oneshot, task::JoinHandle};
use twilight_bridge::wire::BridgeAudioPacket;

#[derive(Clone)]
pub(crate) struct DeckState {
    pub index: usize,
    pub position: f64,
    pub playing: bool,
    pub error: Option<String>,
}

pub(crate) struct IndependentDeck {
    engine: Arc<tae::Engine>,
    dsp: tae::DspOrchestrator,
    sender: Arc<BridgeSender>,
    state: Arc<SyncMutex<DeckState>>,
    pump: Option<JoinHandle<()>>,
}
impl Drop for IndependentDeck {
    fn drop(&mut self) {
        if let Some(task) = self.pump.take() {
            task.abort();
        }
        let _ = self.engine.stop();
    }
}

pub(super) fn applied_volume(volume: f32, trim: f32) -> f64 {
    (f64::from(volume) * 10_f64.powf(f64::from(trim) / 20.)).clamp(0., 1.)
}

fn capture_packet(
    engine: &tae::Engine,
    fmt: BridgeAudioFormat,
    credit: u32,
) -> CoreResult<Option<BridgeAudioPacket>> {
    let typed = fmt.requires_v2_header();
    let (info, wire, mask, bytes) = if typed {
        let block = engine.pull_bridge_audio(credit as usize)?;
        (
            block.info.pcm,
            BridgeWireFormat::from_wire_code(block.info.wire_format)?,
            block.info.channel_mask,
            block.bytes,
        )
    } else {
        let Some(block) =
            engine.pull_bridge_pcm_timeline(credit as usize, fmt.channels as usize, 65536)?
        else {
            return Ok(None);
        };
        (
            block.pcm_info,
            BridgeWireFormat::Float32Le,
            0,
            block
                .pcm_samples
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        )
    };
    if info.frames == 0 {
        return Ok(None);
    }
    if info.frames > credit
        || info.sample_rate != fmt.sample_rate
        || info.channels != fmt.channels
        || wire != fmt.wire_format
        || (typed && mask != fmt.channel_mask)
    {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                crate::i18n::AppLocale::ZhCn,
                "原生音频格式与所选声区输出桥不一致",
                "Native audio format does not match the selected zone Audio Bridge",
            )
            .into(),
        ));
    }
    Ok(Some(BridgeAudioPacket {
        epoch: 0,
        generation: info.generation as f64,
        sample_rate: fmt.sample_rate,
        channels: fmt.channels,
        frames: info.frames,
        credit,
        wire_format: wire,
        channel_mask: mask,
        is_v2: typed,
        payload: bytes.into(),
    }))
}
impl IndependentDeck {
    pub(super) fn signal_engine(&self)->Arc<tae::Engine>{self.engine.clone()}
    pub(crate) fn snapshot(&self) -> DeckState {
        self.state.lock().clone()
    }
    pub(crate) fn set_volume(&self, volume: f32, trim: f32) -> CoreResult<()> {
        self.engine.set_volume(applied_volume(volume, trim))?;
        Ok(())
    }
    pub(crate) fn set_dsp(&self, cfg: &ZoneDspConfig) -> CoreResult<()> {
        zone_dsp::apply(&self.dsp, cfg)?;
        Ok(())
    }
    pub(crate) async fn stop(&mut self) -> CoreResult<()> {
        if let Some(task) = self.pump.take() {
            task.abort();
            let _ = task.await;
        }
        self.engine.stop()?;
        self.state.lock().playing = false;
        if self.sender.is_connected() {
            self.sender.flush().await?;
            self.sender.ping_clock().await?;
        }
        Ok(())
    }

    pub(crate) async fn open(
        sender: Arc<BridgeSender>,
        rec: &PersistedZoneRecord,
        index: usize,
        pos: f64,
        locale: crate::i18n::AppLocale,
        dsp_environment: zone_dsp::Environment,
        input_provider:Arc<dyn tae::InputProvider>,
    ) -> CoreResult<Self> {
        let initial = rec
            .queue
            .get(index)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "声区队列为空，请先载入曲目",
                        "Zone queue is empty; load tracks first",
                    )
                    .into(),
                )
            })?;
        let source = initial.file_path.trim();
        if source.is_empty() || (!source.contains("://") && !Path::new(source).is_file()) {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("无法打开「{}」的音源", initial.title),
                crate::i18n::AppLocale::EnUs => {
                    format!("Unable to open audio source for \"{}\"", initial.title)
                }
            }));
        }
        let f = sender.facts();
        let fmt = BridgeAudioFormat::new(f.sample_rate, f.channels, f.wire_format, f.channel_mask)?;
        if fmt.requires_v2_header() && !sender.capabilities().iter().any(|s| s == "typed-audio-v2")
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "所选输出桥未协商扩展音频格式",
                    "Selected Audio Bridge did not negotiate extended audio format",
                )
                .into(),
            ));
        }
        let engine = Arc::new(tae::Engine::new()?);
        engine.set_input_provider(Some(input_provider))?;
        engine.set_output_backend(&tae::OutputBackend::from_wire("bridge-pcm"))?;
        engine.set_output_device(&twilight_bridge::bridge_capture_device(&fmt))?;
        let dsp = dsp_environment.bind(&engine, &rec.dsp)?;
        engine.set_volume(applied_volume(rec.volume, rec.volume_trim_db))?;
        engine.play(source, pos)?;
        // A FIFO flush + clock reply invalidates every previous grant and confirms the reset.
        sender.flush().await?;
        sender.ping_clock().await?;
        let state = Arc::new(SyncMutex::new(DeckState {
            index,
            position: pos,
            playing: false,
            error: None,
        }));
        let queue = rec.queue.clone();
        let (first, confirm) = oneshot::channel();
        let (out, read, progress) = (sender.clone(), engine.clone(), state.clone());
        let task = tokio::spawn(async move {
            let mut ready = Some(first);
            let result: CoreResult<()> = async {
                let mut baseline = out.facts().consumed_frames;
                let mut route_checked = std::time::Instant::now() - Duration::from_secs(1);
                let mut current = index;
                let mut origin = pos;
                let mut delivered = 0_u64;
                let mut eof = false;
                let mut idle_eof = false;
                let mut interval = tokio::time::interval(Duration::from_millis(5));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    interval.tick().await;
                    if route_checked.elapsed() >= Duration::from_millis(250) {
                        let info = read.playback_info()?;
                        if info.output_backend != "bridge-pcm"
                            || (!info.actual_backend.is_empty()
                                && info.actual_backend != "bridge-pcm")
                        {
                            return Err(CoreError::Conflict(match locale {
                                crate::i18n::AppLocale::ZhCn => format!(
                                    "声区解码器的输出偏离 bridge-pcm（配置 {}，实际 {}），播放已停止",
                                    info.output_backend, info.actual_backend
                                ),
                                crate::i18n::AppLocale::EnUs => format!(
                                    "Zone decoder output drifted from bridge-pcm (configured {}, actual {}); playback stopped",
                                    info.output_backend, info.actual_backend
                                ),
                            }));
                        }
                        route_checked = std::time::Instant::now();
                    }
                    if !out.is_connected() {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "输出桥连接中断；未切换到本机输出",
                                "Audio Bridge connection lost; did not fall back to local output",
                            )
                            .into(),
                        ));
                    }
                    let facts = out.facts();
                    if facts.failed {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "所选输出桥报告播放失败",
                                "Selected Audio Bridge reported playback failure",
                            )
                            .into(),
                        ));
                    }
                    if delivered > 0 {
                        let played = facts
                            .consumed_frames
                            .saturating_sub(baseline)
                            .min(delivered);
                        progress.lock().position = (origin
                            + played as f64 / f64::from(fmt.sample_rate))
                        .min(queue[current].duration.max(origin));
                    }
                    if idle_eof && facts.buffered_frames == 0 {
                        if current + 1 == queue.len() {
                            progress.lock().playing = false;
                            return Ok(());
                        }
                        current += 1;
                        baseline = facts.consumed_frames;
                        origin = 0.;
                        delivered = 0;
                        eof = false;
                        idle_eof = false;
                        let next = &queue[current];
                        read.play(&next.file_path, 0.)?;
                        let mut p = progress.lock();
                        p.index = current;
                        p.position = 0.;
                    }
                    let credit = out.credit_frames().min(2048);
                    if credit == 0 {
                        continue;
                    }
                    if !eof {
                        let native = read.clone();
                        let packet = tokio::task::spawn_blocking(move || {
                            capture_packet(&native, fmt, credit)
                        })
                        .await
                        .map_err(|e| CoreError::Conflict(e.to_string()))??;
                        if let Some(pkt) = packet {
                            let frames = pkt.frames;
                            out.send_audio(pkt).await?;
                            delivered += u64::from(frames);
                            if ready.is_some() {
                                out.ping_clock().await?;
                            }
                            if let Some(ack) = ready.take() {
                                progress.lock().playing = true;
                                let _ = ack.send(Ok(()));
                            }
                            continue;
                        }
                        let info = read.playback_info()?;
                        if info.state == tae::PlaybackState::Error {
                            return Err(CoreError::Conflict(match locale {
                                crate::i18n::AppLocale::ZhCn => {
                                    format!("无法解码「{}」", queue[current].title)
                                }
                                crate::i18n::AppLocale::EnUs => {
                                    format!("Unable to decode \"{}\"", queue[current].title)
                                }
                            }));
                        }
                        eof = delivered > 0 && info.state == tae::PlaybackState::Stopped;
                    }
                    out.send_idle(eof).await?;
                    idle_eof = eof;
                }
            }
            .await;
            if let Err(e) = result {
                if let Some(ack) = ready.take() {
                    let _ = ack.send(Err(e.to_string()));
                }
                let mut s = progress.lock();
                s.playing = false;
                s.error = Some(e.to_string());
            }
            let _ = read.stop();
        });
        let mut deck = Self {
            engine,
            dsp,
            sender,
            state,
            pump: Some(task),
        };
        match tokio::time::timeout(Duration::from_secs(5), confirm).await {
            Ok(Ok(Ok(()))) => Ok(deck),
            result => {
                let message = match result {
                    Ok(Ok(Err(e))) => e,
                    _ => crate::i18n::pick(
                        locale,
                        "未收到所选输出桥的首包确认",
                        "Did not receive first-packet acknowledgement from selected Audio Bridge",
                    )
                    .into(),
                };
                let _ = deck.stop().await;
                Err(CoreError::Conflict(message))
            }
        }
    }
}
impl TwilightRuntime {
    pub(crate) async fn stop_independent(&self, id: &str) -> CoreResult<Option<DeckState>> {
        let deck = self.zones.independent_decks.lock().remove(id);
        if let Some(mut deck) = deck {
            let state = deck.snapshot();
            deck.stop().await?;
            return Ok(Some(state));
        }
        Ok(None)
    }
    pub(super) async fn independent_transport(
        &self,
        id: &str,
        command: ZoneTransportCommand,
    ) -> CoreResult<()> {
        self.independent_transport_checked(id,command,None).await
    }
    pub(super) async fn independent_transport_checked(&self,id:&str,command:ZoneTransportCommand,expected:Option<u64>)->CoreResult<()> {
        let _lane = self.zones.independent_lane.lock().await;
        self.independent_transport_reserved(id,command,expected).await
    }
    /// Caller holds independent_lane for the complete zone ownership change.
    pub(super) async fn independent_transport_reserved(&self,id:&str,command:ZoneTransportCommand,expected:Option<u64>)->CoreResult<()> {
        let locale = self.app.resolved_locale();
        let recorded = self
            .zones
            .zone_sessions
            .read()
            .zones
            .iter()
            .find(|z| z.id == id)
            .cloned()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "声区已移除", "Zone has been removed").into(),
                )
            })?;
        if expected.is_some_and(|r|r!=recorded.revision){return Err(CoreError::Conflict("声区状态已变化".into()))}
        let before = self
            .zones
            .independent_decks
            .lock()
            .get(id)
            .map(IndependentDeck::snapshot);
        let playing = before.as_ref().is_some_and(|p| p.playing);
        let mut index = before
            .as_ref()
            .map(|p| p.index)
            .or(recorded.queue_index)
            .unwrap_or(0);
        let mut pos = before
            .as_ref()
            .map_or(recorded.position_secs, |p| p.position);
        let mut volume = recorded.volume;
        let cmd = match command {
            ZoneTransportCommand::PlayPause if playing => ZoneTransportCommand::Pause,
            ZoneTransportCommand::PlayPause => ZoneTransportCommand::Play,
            c => c,
        };
        let sender = self
            .zones
            .zone_senders
            .lock()
            .await
            .get(id)
            .cloned()
            .filter(|s| s.is_connected());
        if !matches!(
            cmd,
            ZoneTransportCommand::Pause | ZoneTransportCommand::Stop | ZoneTransportCommand::SetVolume(_)
        ) && sender.is_none()
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "输出桥未连接；未切换到本机输出",
                    "Audio Bridge is not connected; did not switch to local output",
                )
                .into(),
            ));
        }
        let mut run = false;
        match cmd {
            ZoneTransportCommand::Play if playing => return Ok(()),
            ZoneTransportCommand::Play => {
                if recorded.queue.is_empty() {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "声区队列为空，请先载入曲目",
                            "Zone queue is empty; load tracks first",
                        )
                        .into(),
                    ));
                }
                if recorded
                    .queue
                    .get(index)
                    .is_some_and(|t| t.duration > 0. && pos >= t.duration)
                {
                    pos = 0.;
                }
                run = true;
            }
            ZoneTransportCommand::Pause | ZoneTransportCommand::Stop => {
                self.stop_independent(id).await?;
                if matches!(cmd,ZoneTransportCommand::Stop){pos=0.;}
            }
            ZoneTransportCommand::Previous | ZoneTransportCommand::Next => {
                if recorded.queue.is_empty() {
                    return Ok(());
                }
                index = if matches!(cmd, ZoneTransportCommand::Next) {
                    (index + 1) % recorded.queue.len()
                } else {
                    (index + recorded.queue.len() - 1) % recorded.queue.len()
                };
                pos = 0.;
                run = true;
            }
            ZoneTransportCommand::Seek(value) => {
                if !value.is_finite() {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "定位时间无效",
                        "Invalid seek time",
                    )));
                }
                let track = recorded
                    .queue
                    .get(index)
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(locale, "声区队列为空", "Zone queue is empty").into(),
                        )
                    })?;
                pos = if track.duration > 0. {
                    value.clamp(0., track.duration)
                } else {
                    value.max(0.)
                };
                if !playing && before.is_some(){self.stop_independent(id).await?;}
                run = playing;
            }
            ZoneTransportCommand::SetVolume(v) => {
                if !v.is_finite() {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "音量无效",
                        "Invalid volume",
                    )));
                }
                volume = v.clamp(0., 1.);
                if let Some(d) = self.zones.independent_decks.lock().get(id) {
                    d.set_volume(volume, recorded.volume_trim_db)?;
                }
            }
            ZoneTransportCommand::PlayPause => unreachable!(),
        }
        if run {
            // A failed next track must not leave the previous one silently playing.
            self.stop_independent(id).await?;
            self.app.playback().register_external_provider_queue(&format!("zone:{id}"),recorded.queue_id.as_deref());
            let deck = IndependentDeck::open(sender.unwrap(), &recorded, index, pos, locale, zone_dsp::Environment::for_zone(self, id)?,self.network_input_provider().clone()).await?;
            self.zones.independent_decks.lock().insert(id.into(), deck);
        }
        let outcome = self.save_deck_position(
            id,
            index,
            pos,
            if run {
                true
            } else {
                playing && matches!(cmd, ZoneTransportCommand::SetVolume(_))
            },
            volume,
        );
        if outcome.is_err() {
            let _ = self.stop_independent(id).await;
        }
        outcome
    }
    pub(crate) fn save_deck_position(
        &self,
        id: &str,
        index: usize,
        pos: f64,
        playing: bool,
        volume: f32,
    ) -> CoreResult<()> {
        let mut current = self.zones.zone_sessions.write();
        let mut next = current.clone();
        let rec = next
            .zones
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "声区已移除",
                        "Zone has been removed",
                    )
                    .into(),
                )
            })?;
        rec.queue_index = (!rec.queue.is_empty()).then_some(index);
        rec.position_secs = pos;
        rec.playing = playing;
        rec.volume = volume;
        rec.revision = rec.revision.saturating_add(1);
        next.revision = next.revision.saturating_add(1);
        next.save_atomic(&self.zones.zones_store_path)?;
        *current = next;
        Ok(())
    }
}
