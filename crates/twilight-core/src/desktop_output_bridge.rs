//! Local/Bridge selector. The reusable sender already owns pinned TLS, receiver
//! pull credits and wire framing. Feed it only blocks acknowledged by the
//! native bridge capture device; no synthetic or wall-clock audio.
use super::*;
#[path = "desktop_bridge_receiver.rs"]
mod receiver;
use std::sync::atomic::{AtomicU64, Ordering};
use twilight_bridge::BridgeReceiverSink;
use twilight_bridge::wire::{BridgeAudioPacket, BridgeEngineHost, BridgeWireFormat};
#[derive(Default)]
pub(super) struct DesktopBridge {
    host: AsyncMutex<Option<receiver::Listening>>,
    lane: AsyncMutex<()>,
    peer: SyncRwLock<Option<(BridgeUri, String)>>,
    session: AsyncMutex<Option<Capture>>,
    revision: AtomicU64,
    error: SyncRwLock<String>,
}
struct Capture {
    task: tokio::task::JoinHandle<()>,
    engine: Arc<tae::Engine>,
    original: OutputConfig,
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBridgeState {
    pub revision: u64,
    pub hosting: bool,
    pub receiving: bool,
    pub selected: bool,
    pub connected: bool,
    pub peer: Option<String>,
    pub group: Option<String>,
    pub error: String,
    pub receiver: Option<twilight_bridge::BridgeReceiverFacts>,
    pub sent_frames: u64,
}
impl DesktopBridge {
    pub(super) fn remember(&self, peer: BridgeUri, name: String) {
        *self.peer.write() = Some((peer, name));
        self.revision.fetch_add(1, Ordering::AcqRel);
    }
    pub(super) async fn release(&self) {
        self.release_for(crate::i18n::AppLocale::ZhCn).await;
    }
    pub(super) async fn release_for(&self, locale: crate::i18n::AppLocale) {
        if let Some(cap) = self.session.lock().await.take() {
            cap.task.abort();
            let _ = cap.task.await;
            let restored = cap
                .engine
                .set_output_backend(&cap.original.output)
                .and_then(|()| cap.engine.set_output_device(&cap.original.device_id))
                .and_then(|()| cap.engine.set_output_config(&cap.original));
            if restored.is_err() {
                let _ = cap.engine.stop();
                *self.error.write() = crate::i18n::pick(
                    locale,
                    "原输出未能恢复，已停止播放；请重新选择设备。",
                    "Failed to restore previous output; playback stopped. Please re-select a device.",
                )
                .into()
            }
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }
}
impl TwilightRuntime {
    pub async fn desktop_bridge_state(&self) -> OutputBridgeState {
        let d = &self.zones.desktop_bridge;
        let zone = self.zones.active_zone();
        let sender = self.zones.bridge_sender.lock().await;
        let selected = matches!(zone, ActiveAudioZone::Bridge { .. });
        let hosted = d.host.lock().await.as_ref().map(|h| h.sink.facts());
        OutputBridgeState {
            hosting: hosted.is_some(),
            receiving: hosted.as_ref().is_some_and(|f| f.started && !f.failed),
            revision: d.revision.load(Ordering::Acquire),
            selected,
            connected: selected
                && sender.as_ref().is_some_and(|s| s.is_connected())
                && d.error.read().is_empty(),
            peer: d.peer.read().as_ref().map(|(_, n)| n.clone()),
            group: if let ActiveAudioZone::SyncGroup { group_name, .. } = zone {
                Some(group_name)
            } else {
                None
            },
            error: d.error.read().clone(),
            receiver: sender.as_ref().map(|s| s.facts()),
            sent_frames: self.zones.desktop_sent.load(Ordering::Relaxed),
        }
    }
    pub async fn desktop_select_output(
        &self,
        revision: u64,
        bridge: bool,
    ) -> CoreResult<OutputBridgeState> {
        let locale = self.app().resolved_locale();
        let d = &self.zones.desktop_bridge;
        let _lane = d.lane.lock().await;
        if d.revision.load(Ordering::Acquire) != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "输出已变化，请重新选择", "Output changed; please re-select")
                    .into(),
            ));
        }
        if d.host.lock().await.is_some() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先关闭接收并撤销邀请",
                    "Please stop receiving and revoke the invitation first",
                )
                .into(),
            ));
        }
        if matches!(self.zones.active_zone(), ActiveAudioZone::SyncGroup { .. }) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "主输出已加入同步组，请使用组控制",
                    "Main output is in a sync group; please use group controls",
                )
                .into(),
            ));
        }
        if bridge {
            let peer = d
                .peer
                .read()
                .as_ref()
                .map(|(p, _)| p.clone())
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "尚未连接输出桥",
                            "Audio Bridge is not connected yet",
                        )
                        .into(),
                    )
                })?;
            self.activate_desktop_bridge(&peer).await?;
        } else {
            self.app().playback().pause()?;
            let cfg =
                super::super::playback::profile_local_output(&self.app().settings().snapshot())?;
            self.switch_to_local_zone(Some(cfg)).await?;
            d.revision.fetch_add(1, Ordering::AcqRel);
            d.error.write().clear();
        }
        Ok(self.desktop_bridge_state().await)
    }
    pub async fn desktop_connect_output(
        &self,
        revision: u64,
        invitation: &str,
    ) -> CoreResult<OutputBridgeState> {
        let locale = self.app().resolved_locale();
        let d = &self.zones.desktop_bridge;
        let _lane = d.lane.lock().await;
        if d.revision.load(Ordering::Acquire) != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "输出已变化，请重新连接", "Output changed; please reconnect")
                    .into(),
            ));
        }
        if d.host.lock().await.is_some() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先关闭接收并撤销邀请",
                    "Please stop receiving and revoke the invitation first",
                )
                .into(),
            ));
        }
        if matches!(self.zones.active_zone(), ActiveAudioZone::SyncGroup { .. }) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "主输出已加入同步组，请使用组控制",
                    "Main output is in a sync group; please use group controls",
                )
                .into(),
            ));
        }
        let peer = BridgeUri::parse(invitation).map_err(|_| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "输出桥邀请无效",
                "Invalid Audio Bridge invitation",
            ))
        })?;
        self.activate_desktop_bridge(&peer).await?;
        Ok(self.desktop_bridge_state().await)
    }
    async fn activate_desktop_bridge(&self, peer: &BridgeUri) -> CoreResult<()> {
        let locale = self.app().resolved_locale();
        let n = self
            .app()
            .playback()
            .native()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "音频引擎尚未就绪，当前输出未改变",
                        "Audio engine is not ready; current output unchanged",
                    )
                    .into(),
                )
            })?;
        // Complete authentication before touching the user's current playback.
        let mut sender = BridgeSender::connect(peer, "Twilight Echo")
            .await
            .map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("输出桥连接失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Audio Bridge connection failed: {e}"),
                })
            })?;
        let facts = sender.facts();
        let supports_typed = sender.capabilities().iter().any(|s| s == "typed-audio-v2");
        let fmt = twilight_bridge::BridgeAudioFormat::new(
            facts.sample_rate,
            facts.channels,
            facts.wire_format,
            facts.channel_mask,
        )?;
        let typed = fmt.requires_v2_header();
        if typed && !supports_typed {
            sender.close().await;
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "接收端未协商扩展音频格式",
                    "Receiver did not negotiate extended audio format",
                )
                .into(),
            ));
        }
        self.app().playback().pause()?;
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        let original = n.router.committed_config();
        let engine = n.engine.clone();
        let capture = bridge_capture_device(&fmt);
        let backend = tae::types::OutputBackend::Other(
            if typed { "bridge-stream" } else { "bridge-pcm" }.into(),
        );
        let result = engine
            .set_output_backend(&backend)
            .and_then(|()| engine.set_output_device(&capture));
        if let Err(e) = result {
            let r = engine
                .set_output_backend(&original.output)
                .and_then(|()| engine.set_output_device(&original.device_id))
                .and_then(|()| engine.set_output_config(&original));
            if r.is_err() {
                let _ = engine.stop();
            }
            sender.close().await;
            *self.zones.active_zone.write() = ActiveAudioZone::Local;
            return Err(e.into());
        }
        let name = if facts.device_name.is_empty() {
            sender.peer_name().into()
        } else {
            format!("{} · {}", sender.peer_name(), facts.device_name)
        };
        *self.zones.active_zone.write() = ActiveAudioZone::Bridge {
            uri: peer.to_uri_string(),
            device_name: Some(name.clone()),
            capture_device: capture,
            sample_rate: fmt.sample_rate,
            channels: fmt.channels,
        };
        self.zones.desktop_sent.store(0, Ordering::Release);
        self.zones.desktop_bridge.error.write().clear();
        self.zones.desktop_bridge.remember(peer.clone(), name);
        *self.zones.bridge_sender.lock().await = Some(sender);
        let zones = Arc::downgrade(&self.zones);
        let read = engine.clone();
        let task = tokio::spawn(async move {
            let mut last_idle = false;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(8)).await;
                let Some(zone) = zones.upgrade() else { return };
                let sender = zone.bridge_sender.lock().await;
                let Some(sender) = sender.as_ref() else {
                    return;
                };
                if !sender.is_connected() {
                    *zone.desktop_bridge.error.write() = crate::i18n::pick(
                        zone.resolved_locale(),
                        "输出桥连接中断；请重新连接。",
                        "Audio Bridge disconnected; please reconnect.",
                    )
                    .into();
                    let _ = read.stop();
                    return;
                }
                let credit = sender.credit_frames().min(2048);
                if credit == 0 {
                    continue;
                }
                let result = async {
                    let (frames, rate, channels, format, mask, generation, payload) = if typed {
                        let max = credit as usize * fmt.channels as usize * 8;
                        let block = BridgeEngineHost::pull_audio(&read, max, credit as usize)?;
                        (
                            block.info.pcm.frames,
                            block.info.pcm.sample_rate,
                            block.info.pcm.channels,
                            BridgeWireFormat::from_wire_code(block.info.wire_format)?,
                            block.info.channel_mask,
                            block.info.pcm.generation,
                            block.bytes,
                        )
                    } else {
                        let Some(block) = read.pull_bridge_pcm_timeline(
                            credit as usize,
                            fmt.channels as usize,
                            65536,
                        )?
                        else {
                            if !last_idle {
                                sender.send_idle(false).await?;
                                last_idle = true;
                            }
                            return Ok::<(), CoreError>(());
                        };
                        let bytes = block
                            .pcm_samples
                            .into_iter()
                            .flat_map(f32::to_le_bytes)
                            .collect();
                        (
                            block.pcm_info.frames,
                            block.pcm_info.sample_rate,
                            block.pcm_info.channels,
                            BridgeWireFormat::Float32Le,
                            0,
                            block.pcm_info.generation,
                            bytes,
                        )
                    };
                    if frames == 0 {
                        if !last_idle {
                            sender.send_idle(false).await?;
                            last_idle = true
                        }
                        return Ok(());
                    }
                    if frames > credit
                        || rate != fmt.sample_rate
                        || channels != fmt.channels
                        || format != fmt.wire_format
                        || typed && mask != fmt.channel_mask
                    {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                zone.resolved_locale(),
                                "原生音频块与协商格式不符",
                                "Native audio block does not match negotiated format",
                            )
                            .into(),
                        ));
                    }
                    sender
                        .send_audio(BridgeAudioPacket {
                            epoch: 0,
                            generation: generation as f64,
                            sample_rate: rate,
                            channels,
                            frames,
                            credit,
                            wire_format: format,
                            channel_mask: mask,
                            is_v2: typed,
                            payload: payload.into(),
                        })
                        .await?;
                    last_idle = false;
                    zone.desktop_sent
                        .fetch_add(u64::from(frames), Ordering::Relaxed);
                    Ok(())
                }
                .await;
                if let Err(e) = result {
                    *zone.desktop_bridge.error.write() = e.to_string();
                    let _ = read.stop();
                    return;
                }
            }
        });
        *self.zones.desktop_bridge.session.lock().await = Some(Capture {
            task,
            engine,
            original,
        });
        self.refresh_remote_snapshot().await;
        Ok(())
    }
}
