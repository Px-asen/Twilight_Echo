use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use twilight_bridge::wire::BridgeAudioPacket;
use twilight_bridge::{BridgeClockMonitor, BridgeError, BridgeSourceTimeline};

struct Capture {
    engine: Arc<tae::Engine>,
    pump: tokio::task::JoinHandle<()>,
    dsp_delay_ms: f64,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.pump.abort();
        let _ = self.engine.stop();
    }
}
pub(super) struct ZoneSyncMemberOutput {
    zone_id: String,
    sender: Arc<BridgeSender>,
    delay: f64,
    window: zone_transitions::Window,
    mode: GroupAutoMixMode,
    position: f64,
    volume: f32,
    trim: f32,
    dsp_config: ZoneDspConfig,
    dsp_environment: zone_dsp::Environment,
    input_provider:Arc<dyn tae::InputProvider>,
    clock: SyncMutex<BridgeClockMonitor>,
    capture: SyncMutex<Option<Capture>>,
    error: Arc<SyncMutex<Option<String>>>,
    timeline: Arc<SyncMutex<Option<BridgeSourceTimeline>>>,
    window_transition_serial: AtomicU64,
    locale: crate::i18n::AppLocale,
}
fn fail(msg: impl std::fmt::Display) -> BridgeError {
    BridgeError::SyncFault(msg.to_string())
}
impl ZoneSyncMemberOutput {
    pub(super) fn new(
        id: String,
        sender: Arc<BridgeSender>,
        delay: f64,
        window: &zone_transitions::Window,
        mode: GroupAutoMixMode,
        position: f64,
        volume: f32,
        trim: f32,
        config: &ZoneDspConfig,
        locale: crate::i18n::AppLocale,
        dsp_environment: zone_dsp::Environment,
        input_provider:Arc<dyn tae::InputProvider>,
    ) -> Self {

        Self {
            zone_id: id,
            sender,
            delay,
            window: window.clone(),
            mode,
            position,
            volume,
            trim,
            dsp_config: config.clone(),
            dsp_environment,
            input_provider,
            clock: SyncMutex::new(BridgeClockMonitor::new()),
            capture: SyncMutex::new(None),
            error: Default::default(),
            timeline: Default::default(),
            window_transition_serial: AtomicU64::new(0),
            locale,
        }
    }
    pub(super) fn native_engine(&self) -> CoreResult<Arc<tae::Engine>> {
        self.capture
            .lock()
            .as_ref()
            .map(|c| c.engine.clone())
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(self.locale, "成员解码器已关闭", "Member decoder is closed")
                        .into(),
                )
            })
    }
    pub(super) fn initial_dsp_delay_ms(&self) -> Option<f64> {
        self.capture.lock().as_ref().map(|c| c.dsp_delay_ms)
    }
    pub(super) fn source_timeline(&self) -> Option<BridgeSourceTimeline> {
        self.timeline.lock().clone()
    }
    pub(super) fn presented_seconds(&self) -> Option<f64> {
        let f = self.sender.facts();
        Some(f.timed_start?.presented_media_frames? / f64::from(f.sample_rate))
    }
    pub(super) async fn rebind(
        &self,
        expected: &tae::QueueItem,
        items: &[tae::QueueItem],
    ) -> CoreResult<()> {
        let e = self.native_engine()?;
        let prior_serial = self.window_transition_serial.load(Ordering::Acquire);
        let mut timeline = self.source_timeline();
        let mut index = e.queue_state()?.current_index;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        while timeline
            .as_ref()
            .is_some_and(|t| t.transition_serial > prior_serial)
            && index != 1
        {
            if tokio::time::Instant::now() >= deadline {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        self.locale,
                        "成员原生队列切换确认超时",
                        "Timed out confirming member native queue transition",
                    )
                    .into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            index = e.queue_state()?.current_index;
            timeline = self.source_timeline();
        }
        if !e.rebind_queue(items, 0, "sequential", Some(expected), index)? {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.locale,
                    "成员已离开衔接后的 occurrence",
                    "Member left the post-transition occurrence",
                )
                .into(),
            ));
        }
        if let Some(t) = timeline {
            self.window_transition_serial
                .store(t.transition_serial, Ordering::Release);
        }
        Ok(())
    }
    async fn sample_clock(&self) -> BridgeResult<()> {
        let sample = self.sender.ping_clock().await?;
        self.clock
            .lock()
            .record_exchange(sample)
            .ok_or_else(|| {
                fail(crate::i18n::pick(
                    self.locale,
                    "接收端时钟采样无效",
                    "Receiver clock sample is invalid",
                ))
            })?;
        Ok(())
    }
    fn negotiated(&self, _rate: u32, channels: u32) -> BridgeResult<BridgeAudioFormat> {
        let f = self.sender.facts();
        if !self.sender.is_connected() {
            return Err(fail(crate::i18n::pick(
                self.locale,
                "输出桥已断开",
                "Audio Bridge disconnected",
            )));
        }
        if !f.adaptive_supported || f.timed_start.as_ref().is_none_or(|t| !t.supported) {
            return Err(fail(crate::i18n::pick(
                self.locale,
                "接收端没有报告定时、可调速输出能力",
                "Receiver did not report timed adaptive output capability",
            )));
        }
        if f.wire_format != BridgeWireFormat::Float32Le
            || f.channels != channels
            || f.sample_rate < 44_100
            || f.sample_rate > 192_000
        {
            return Err(fail(crate::i18n::pick(
                self.locale,
                "成员需要 44.1–192 kHz 双声道浮点 PCM 输出桥",
                "Member requires a 44.1–192 kHz 2ch float PCM Audio Bridge",
            )));
        }
        BridgeAudioFormat::new(
            f.sample_rate,
            channels,
            BridgeWireFormat::Float32Le,
            f.channel_mask,
        )
    }
}
impl SyncGroupMemberOutput for ZoneSyncMemberOutput {
    fn zone_id(&self) -> &str {
        &self.zone_id
    }
    fn downstream_delay_ms(&self) -> f64 {
        self.delay
    }
    fn set_volume(&self, value: f32) -> BridgeResult<()> {
        let capture = self.capture.lock();
        let e = capture.as_ref().ok_or_else(|| {
            fail(crate::i18n::pick(
                self.locale,
                "成员解码器尚未准备",
                "Member decoder is not ready yet",
            ))
        })?;
        e.engine
            .set_volume(zone_deck::applied_volume(value, self.trim))
            .map_err(fail)
    }
    fn prepare_timed(
        &self,
        rate: u32,
        channels: u32,
    ) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async move {
            let format = self.negotiated(rate, channels)?;
            let member_rate = format.sample_rate;
            self.window_transition_serial.store(0, Ordering::Release);
            self.sample_clock().await?;
            let engine = Arc::new(tae::Engine::new().map_err(fail)?);
            engine.set_input_provider(Some(self.input_provider.clone())).map_err(fail)?;
            engine
                .set_output_backend(&tae::OutputBackend::from_wire("bridge-pcm"))
                .map_err(fail)?;
            engine
                .set_output_device(&twilight_bridge::bridge_capture_device(&format))
                .map_err(fail)?;
            let _dsp = self.dsp_environment.bind(&engine, &self.dsp_config).map_err(fail)?;
            engine
                .set_volume(zone_deck::applied_volume(self.volume, self.trim))
                .map_err(fail)?;
            self.sender.prepare_timed(true).await?;
            engine
                .set_bridge_queue_control(true, "", None)
                .map_err(fail)?;
            engine
                .set_bridge_auto_mix_mode(self.mode.as_wire())
                .map_err(fail)?;
            engine.load_queue(&self.window.items, 0).map_err(fail)?;
            engine.set_play_mode("sequential").map_err(fail)?;
            engine.set_playback_rate(1.).map_err(fail)?;
            engine
                .play(&self.window.items[0].source, self.position)
                .map_err(fail)?;
            engine.commit_bridge_source_controls().map_err(fail)?;
            let graph = engine.dsp_graph_status().map_err(fail)?;
            let dsp_delay_ms = if graph.total_latency_frames == 0 {
                0.0
            } else if graph.latency_sample_rate > 0 {
                graph.total_latency_frames as f64 * 1000.0 / f64::from(graph.latency_sample_rate)
            } else {
                return Err(fail(crate::i18n::pick(
                    self.locale,
                    "解码端 DSP 没有报告时延采样率",
                    "Decoder DSP did not report latency sample rate",
                )));
            };
            let e = engine.clone();
            let sender = self.sender.clone();
            let error = self.error.clone();
            let timeline = self.timeline.clone();
            let locale = self.locale;
            let pump = tokio::spawn(async move {
                let result: BridgeResult<()> = async {
                    let mut timer = tokio::time::interval(Duration::from_millis(5));
                    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    let mut delivered = false;
                    loop {
                        timer.tick().await;
                        if !sender.is_connected() {
                            return Err(fail(crate::i18n::pick(
                                locale,
                                "输出桥已断开",
                                "Audio Bridge disconnected",
                            )));
                        }
                        let credit = sender.credit_frames().min(2048);
                        if credit == 0 {
                            continue;
                        }
                        let read = e.clone();
                        let block = tokio::task::spawn_blocking(move || {
                            read.pull_bridge_pcm_timeline(credit as usize, channels as usize, 65536)
                        })
                        .await
                        .map_err(fail)?
                        .map_err(fail)?;
                        let Some(block) = block else {
                            if delivered
                                && e.playback_info().map_err(fail)?.state
                                    == tae::PlaybackState::Stopped
                            {
                                sender.send_idle(true).await?;
                            }
                            continue;
                        };
                        let info = block.pcm_info;
                        // The audio DLL returns the capture counters; the matching transport epoch lives on the sender.
                        let mut message: serde_json::Value =
                            serde_json::from_str(&block.timeline_json).map_err(fail)?;
                        if !message.is_null() {
                            message["epoch"] = serde_json::json!(sender.transport_epoch());
                            let t: BridgeSourceTimeline =
                                serde_json::from_value(message).map_err(fail)?;
                            t.validate()?;
                            if t.generation != info.generation
                                || t.sample_rate != info.sample_rate
                                || t.frames < u64::from(info.frames)
                            {
                                return Err(fail(crate::i18n::pick(
                                    locale,
                                    "原生时间线与 PCM 块不匹配",
                                    "Native timeline does not match PCM block",
                                )));
                            }
                            *timeline.lock() = Some(t);
                        }
                        if info.playing == 0 || info.frames == 0 {
                            sender.send_idle(info.playing == 0 && delivered).await?;
                            continue;
                        }
                        if info.channels != channels
                            || info.sample_rate != member_rate
                            || info.frames > credit
                        {
                            return Err(fail(crate::i18n::pick(
                                locale,
                                "PCM 与接收端协商格式不一致",
                                "PCM does not match receiver negotiated format",
                            )));
                        }
                        delivered = true;
                        sender
                            .send_audio(BridgeAudioPacket {
                                epoch: 0,
                                generation: info.generation as f64,
                                sample_rate: member_rate,
                                channels,
                                frames: info.frames,
                                credit,
                                wire_format: BridgeWireFormat::Float32Le,
                                channel_mask: 0,
                                is_v2: false,
                                payload: block
                                    .pcm_samples
                                    .into_iter()
                                    .flat_map(f32::to_le_bytes)
                                    .collect::<Vec<_>>()
                                    .into(),
                            })
                            .await?;
                    }
                }
                .await;
                if let Err(e) = result {
                    *error.lock() = Some(e.to_string());
                }
            });
            *self.capture.lock() = Some(Capture {
                engine,
                pump,
                dsp_delay_ms,
            });
            Ok(())
        })
    }
    fn observe(&self) -> twilight_bridge::BoxFuture<'_, BridgeResult<MemberObservation>> {
        Box::pin(async move {
            if let Some(e) = self.error.lock().as_ref() {
                return Err(fail(e));
            }
            if !self.sender.is_connected() {
                return Err(fail(crate::i18n::pick(
                    self.locale,
                    "输出桥已断开",
                    "Audio Bridge disconnected",
                )));
            }
            if monotonic_ms() - self.clock.lock().status().updated_at_ms > 500. {
                self.sample_clock().await?;
            }
            let f = self.sender.facts();
            let t = f
                .timed_start
                .as_ref()
                .ok_or_else(|| {
                    fail(crate::i18n::pick(
                        self.locale,
                        "缺少定时输出状态",
                        "Missing timed output status",
                    ))
                })?;
            let c = f.clock.as_ref().ok_or_else(|| {
                fail(crate::i18n::pick(
                    self.locale,
                    "缺少接收端设备时钟",
                    "Missing receiver device clock",
                ))
            })?;
            self.clock.lock().record_device_clock(c);
            let ready = t.state == "prepared"
                && (f.buffered_frames >= f.prebuffer_frames || t.ended && f.buffered_frames > 0)
                && c.valid
                && c.supported;
            let latency = self
                .capture
                .lock()
                .as_ref()
                .ok_or_else(|| {
                    fail(crate::i18n::pick(
                        self.locale,
                        "解码端尚未准备完成",
                        "Decoder is not ready yet",
                    ))
                })?
                .dsp_delay_ms;
            Ok(MemberObservation {
                drained: t.ended && f.buffered_frames == 0,
                ready,
                failed: f.failed || !t.error.is_empty(),
                error: (!t.error.is_empty()).then(|| t.error.clone()),
                dsp_delay_ms: latency,
                sample_rate: f.sample_rate,
                generation: c.stream_generation,
                presented_media_frames: t.presented_media_frames,
                device_start_at_ms: t.device_start_at_ms,
                output_clock: f.clock.clone(),
                effective_ppm: f.adaptive.as_ref().map_or(0., |a| a.effective_ppm),
                uncertainty_ms: self.clock.lock().status().uncertainty_ms,
                timeline: self.timeline.lock().clone(),
            })
        })
    }
    fn arm_timed(
        &self,
        at: f64,
        generation: u64,
        frame: u64,
    ) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async move {
            let c = self
                .sender
                .facts()
                .clock
                .ok_or_else(|| {
                    fail(crate::i18n::pick(
                        self.locale,
                        "接收端未报告时钟纪元",
                        "Receiver did not report clock epoch",
                    ))
                })?;
            self.sender
                .arm_timed(at, generation, c.epoch, frame)
                .await?;
            Ok(())
        })
    }
    fn set_timed_correction(
        &self,
        ppm: f64,
        generation: u64,
    ) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async move {
            let c = self
                .sender
                .facts()
                .clock
                .ok_or_else(|| {
                    fail(crate::i18n::pick(
                        self.locale,
                        "接收端未报告时钟纪元",
                        "Receiver did not report clock epoch",
                    ))
                })?;
            self.sender
                .set_timed_correction(ppm, generation, c.epoch)
                .await?;
            Ok(())
        })
    }
    fn pause(&self) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async move {
            self.capture.lock().take();
            self.sender.cancel_timed().await?;
            Ok(())
        })
    }
    fn core_to_member_ms(&self, ms: f64) -> f64 {
        self.clock.lock().core_to_receiver_ms(ms).unwrap_or(ms)
    }
    fn member_to_core_ms(&self, ms: f64) -> f64 {
        self.clock.lock().receiver_to_core_ms(ms).unwrap_or(ms)
    }
    fn advance_gapless(
        &self,
        current_entry_id: &str,
        next_entry_id: &str,
    ) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        let cur = current_entry_id.to_string();
        let nxt = next_entry_id.to_string();
        Box::pin(async move {
            let e = self.native_engine().map_err(fail)?;
            e.set_bridge_queue_control(true, &cur, Some(&nxt))
                .map_err(fail)
        })
    }
    fn cancel_automix(&self) -> twilight_bridge::BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async move {
            let engine = self.capture.lock().as_ref().map(|c| c.engine.clone());
            if let Some(e) = engine {
                e.cancel_native_automix().map_err(fail)?;
            }
            Ok(())
        })
    }
}
