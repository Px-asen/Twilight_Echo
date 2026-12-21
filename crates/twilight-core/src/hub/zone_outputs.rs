use super::*;

/// Active output zone currently driven by [`TwilightRuntime`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ActiveAudioZone {
    /// Local native `tae::Engine` WASAPI/ASIO/Auto audio device.
    #[default]
    Local,
    /// Remote `twilight-bridge://` TLS PCM/DoP/DSD receiver.
    Bridge {
        uri: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_name: Option<String>,
        capture_device: String,
        sample_rate: u32,
        channels: u32,
    },
    /// Multi-room synchronized Sync Group (`SyncGroupEngine`).
    SyncGroup {
        group_id: String,
        group_name: String,
    },
    /// UPnP/DLNA AVTransport renderer.
    Dlna { device: CastDeviceInfo },
    /// Google Cast / Chromecast TLS receiver.
    Chromecast {
        name: String,
        host: String,
        port: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usn: Option<String>,
    },
}

impl ZoneRuntimeManager {
    pub fn attach_settings(&self, settings: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
        if settings.resolved_locale() == crate::i18n::AppLocale::EnUs {
            let mut status = self.discovery_status.write();
            if *status == "未启动" {
                *status = "Not started".to_string();
            }
        }
    }

    pub fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    fn load(
        catalog_path: PathBuf,
        zones_store_path: PathBuf,
        db: &twilight_db::TwilightDb,
    ) -> CoreResult<Self> {
        Self::load_for(
            catalog_path,
            zones_store_path,
            db,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub(super) fn load_for(
        catalog_path: PathBuf,
        zones_store_path: PathBuf,
        db: &twilight_db::TwilightDb,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Self> {
        let catalog = GroupCatalog::load_or_empty(&catalog_path)?;
        let zone_sessions = hub_zones::ZoneSessionsStore::load_or_default(&zones_store_path);
        let groups = hub_zones::zone_group_queue::load_for(db, &zone_sessions, &catalog, locale);
        Ok(Self {
            catalog_path,
            catalog: SyncRwLock::new(catalog),
            zones_store_path,
            zone_sessions: SyncRwLock::new(zone_sessions),
            independent_decks: SyncMutex::new(HashMap::new()),
            independent_lane: AsyncMutex::new(()),
            group_lane: AsyncMutex::new(()),
            zone_senders: AsyncMutex::new(HashMap::new()),
            sync_group_runtime: SyncRwLock::new(groups),
            sync_group_engines: AsyncMutex::new(HashMap::new()),
            bridge_host: AsyncMutex::new(hub_zones::ExtendedBridgeHost::default()),
            cast_devices: SyncRwLock::new(Vec::new()),
            cast_clock: Default::default(),
            cast_playback: Default::default(),
            cast_lane: AsyncMutex::new(()),
            cast_generation: tokio::sync::watch::channel(0).0,
            cast_lease: SyncMutex::new(None),
            cast_selected_only: AtomicBool::new(false),
            active_zone: SyncRwLock::new(ActiveAudioZone::Local),
            bridge_sender: AsyncMutex::new(None),
            desktop_bridge: Default::default(),
            desktop_sent: Default::default(),
            sync_group: AsyncMutex::new(None),
            dlna: DlnaClient::new(),
            chromecast: AsyncMutex::new(None),
            remote_server: AsyncMutex::new(None),
            discovery_advertiser: AsyncMutex::new(None),
            discovery_status: SyncRwLock::new("未启动".to_string()),
            discovery_error: SyncRwLock::new(None),
            desktop_remote_lane: AsyncMutex::new(()),
            desktop_remote_error: SyncRwLock::new(None),
            settings: std::sync::OnceLock::new(),
        })
    }

    /// Returns the currently active playback zone.
    pub fn active_zone(&self) -> ActiveAudioZone {
        self.active_zone.read().clone()
    }

    /// Lists persisted multi-room Sync Group definitions.
    pub fn list_sync_groups(&self) -> Vec<SyncGroupDescriptor> {
        self.catalog.read().groups.clone()
    }

    /// Saves or updates a validated Sync Group in `audio-sync-groups.json`.
    pub fn save_sync_group(&self, descriptor: SyncGroupDescriptor) -> CoreResult<()> {
        let mut guard = self.catalog.write();
        let mut next = guard.clone();
        next.upsert(descriptor)?;
        next.save_atomic(&self.catalog_path)?;
        *guard = next;
        Ok(())
    }

    /// Removes a Sync Group by ID and updates `audio-sync-groups.json` if found.
    pub fn remove_sync_group(&self, group_id: &str) -> CoreResult<bool> {
        let mut guard = self.catalog.write();
        let mut next = guard.clone();
        let removed = next.remove(group_id);
        if removed {
            next.save_atomic(&self.catalog_path)?;
            *guard = next;
        }
        Ok(removed)
    }

    /// Accesses the shared [`DlnaClient`] for discovery and UPnP SOAP control.
    pub fn dlna_client(&self) -> &DlnaClient {
        &self.dlna
    }

    pub(super) fn next_cast_intent(&self) -> u64 {
        let mut next = 0;
        self.cast_generation.send_modify(|g| {
            *g = g.wrapping_add(1);
            next = *g;
        });
        next
    }
    /// Caller owns cast_lane. A failed STOP keeps the active receiver and lease.
    pub(super) async fn release_remote_zone_transports(&self) -> CoreResult<()> {
        self.release_cast_outputs(false).await
    }
    pub(super) async fn release_cast_outputs(&self, keep_selected: bool) -> CoreResult<()> {
        let lease = self
            .cast_lease
            .lock()
            .as_ref()
            .map(|l| (l.device.clone(), l.stop_acknowledged));
        let active = self.active_zone.read().clone();
        let stop = match lease {
            Some((_, true)) => None,
            Some((device, false)) => Some((device.protocol.clone(), Some(device))),
            None if self.cast_selected_only.load(Ordering::Acquire) => None,
            None => match &active {
                ActiveAudioZone::Dlna { device } => {
                    Some((twilight_bridge::CastProtocol::Dlna, Some(device.clone())))
                }
                ActiveAudioZone::Chromecast { .. } => {
                    Some((twilight_bridge::CastProtocol::Chromecast, None))
                }
                _ => None,
            },
        };
        if let Some((protocol, device)) = stop {
            match protocol {
                twilight_bridge::CastProtocol::Dlna => self.dlna.stop(&device.unwrap()).await?,
                twilight_bridge::CastProtocol::Chromecast => {
                    self.chromecast
                        .lock()
                        .await
                        .as_ref()
                        .ok_or_else(|| {
                            CoreError::Conflict(
                                crate::i18n::pick(
                                    self.resolved_locale(),
                                    "投送接收端会话已丢失",
                                    "Cast receiver session was lost",
                                )
                                .into(),
                            )
                        })?
                        .stop()
                        .await?
                }
            }
        }
        {
            let mut owner = self.cast_lease.lock();
            if let Some(lease) = owner.as_mut() {
                lease.stop_acknowledged = true;
                lease.release()?;
            }
            owner.take();
        }
        self.cast_selected_only.store(false, Ordering::Release);
        if !keep_selected {
            if let Some(pb) = self.cast_playback.get().and_then(std::sync::Weak::upgrade) {
                pb.cast_release();
            }
            *self.cast_clock.lock() = Default::default();
        }
        if matches!(
            active,
            ActiveAudioZone::Dlna { .. } | ActiveAudioZone::Chromecast { .. }
        ) {
            *self.active_zone.write() = ActiveAudioZone::Local;
        }
        self.desktop_bridge
            .release_for(self.resolved_locale())
            .await;
        if let Some(mut sender) = self.bridge_sender.lock().await.take() {
            sender.close().await;
        }
        if let Some(mut group) = self.sync_group.lock().await.take() {
            let _ = group.engine.pause().await;
        }
        if let Some(mut cast) = self.chromecast.lock().await.take() {
            cast.close().await;
        }
        Ok(())
    }
}

impl TwilightRuntime {
    /// Switches active audio zone back to local output (disconnecting Bridge/SyncGroup/Cast transports).
    pub async fn switch_to_local_zone(
        &self,
        output_config: Option<OutputConfig>,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.next_cast_intent();
        let _cast = self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        if let Some(cfg) = output_config
            && self.app.playback().native().is_some()
        {
            self.app.playback().apply_output_config(cfg)?;
        }
        let zone = ActiveAudioZone::Local;
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Switches active zone to an encrypted `twilight-bridge://` receiver endpoint.
    pub async fn switch_to_bridge_zone(
        &self,
        uri_str: &str,
        sample_rate: u32,
        channels: u32,
    ) -> CoreResult<ActiveAudioZone> {
        let uri = BridgeUri::parse(uri_str)?;
        self.zones.next_cast_intent();
        let _cast = self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        let sender = BridgeSender::connect(&uri, "twilight-echo-core").await?;
        let facts = sender.facts();
        let peer_name = sender.peer_name().to_string();
        let format = twilight_bridge::BridgeAudioFormat::new(
            sample_rate.max(44_100),
            channels.max(2),
            twilight_bridge::wire::BridgeWireFormat::Float32Le,
            0,
        )?;
        let capture_device = bridge_capture_device(&format);
        self.zones.desktop_bridge.remember(
            uri.clone(),
            if facts.device_name.is_empty() {
                peer_name.clone()
            } else {
                format!("{peer_name} · {}", facts.device_name)
            },
        );
        *self.zones.bridge_sender.lock().await = Some(sender);

        let zone = ActiveAudioZone::Bridge {
            uri: uri.to_uri_string(),
            device_name: if !facts.device_name.is_empty() {
                Some(facts.device_name)
            } else {
                Some(peer_name)
            },
            capture_device,
            sample_rate: format.sample_rate,
            channels: format.channels,
        };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Executes an atomic [`BridgeSender`] clock ping if a Bridge zone is active.
    pub async fn ping_active_bridge_clock(
        &self,
    ) -> CoreResult<Option<twilight_bridge::BridgeClockSample>> {
        let guard = self.zones.bridge_sender.lock().await;
        let Some(ref sender) = *guard else {
            return Ok(None);
        };
        Ok(Some(sender.ping_clock().await?))
    }

    /// Starts coordinated multi-room playback on a configured [`SyncGroupDescriptor`].
    pub async fn switch_to_sync_group(
        &self,
        group_id: &str,
        outputs: Vec<Arc<dyn SyncGroupMemberOutput>>,
        sample_rate: u32,
        media_frame: u64,
    ) -> CoreResult<SyncGroupEngineState> {
        let desc = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::NotFound(format!("sync group `{group_id}` not found")))?;

        self.zones.next_cast_intent();
        let _cast = self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        let mut engine = SyncGroupEngine::new(outputs, sample_rate)?;
        let state = engine.start_coordinated(media_frame).await?.clone();
        *self.zones.sync_group.lock().await = Some(ActiveSyncGroupSession {
            group_id: desc.id.clone(),
            group_name: desc.name.clone(),
            engine,
        });
        *self.zones.active_zone.write() = ActiveAudioZone::SyncGroup {
            group_id: desc.id,
            group_name: desc.name,
        };
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Advances steady-state PI drift correction on the active [`SyncGroupEngine`], if running.
    pub async fn tick_active_sync_group(
        &self,
        now_ms: f64,
    ) -> CoreResult<Option<SyncGroupEngineState>> {
        let mut guard = self.zones.sync_group.lock().await;
        let Some(ref mut session) = *guard else {
            return Ok(None);
        };
        Ok(Some(session.engine.tick(now_ms).await?.clone()))
    }

    /// Returns `(group_id, group_name, engine_state)` for the active Sync Group session, if any.
    pub async fn active_sync_group_snapshot(
        &self,
    ) -> Option<(String, String, SyncGroupEngineState)> {
        let guard = self.zones.sync_group.lock().await;
        guard.as_ref().map(|s| {
            (
                s.group_id.clone(),
                s.group_name.clone(),
                s.engine.state().clone(),
            )
        })
    }

    /// Pauses the active Sync Group session without clearing persisted catalog entries.
    pub async fn pause_active_sync_group(&self) -> CoreResult<()> {
        let mut guard = self.zones.sync_group.lock().await;
        if let Some(ref mut session) = *guard {
            session.engine.pause().await?;
        }
        Ok(())
    }

    /// Casts a media URL to a discovered UPnP/DLNA renderer and switches the active zone to `Dlna`.
    pub async fn cast_to_dlna(
        &self,
        device: CastDeviceInfo,
        media_url: &str,
        title: &str,
        artist: Option<&str>,
        album: Option<&str>,
        content_type: Option<&str>,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.next_cast_intent();
        let _cast = self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        self.zones
            .dlna
            .load_and_play(&device, media_url, title, artist, album, content_type)
            .await?;
        let zone = ActiveAudioZone::Dlna { device };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Connects to a Chromecast TLS receiver, loads media into the Default Media Receiver,
    /// and switches the active zone to `Chromecast`.
    pub async fn cast_to_chromecast(
        &self,
        host: &str,
        port: u16,
        name: &str,
        usn: Option<String>,
        content_id: &str,
        content_type: &str,
        title: &str,
        artist: &str,
        album: &str,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.next_cast_intent();
        let _cast = self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        let client = ChromecastClient::connect(host, port).await?;
        client
            .load_media(content_id, content_type, title, artist, album)
            .await?;
        *self.zones.chromecast.lock().await = Some(client);
        let zone = ActiveAudioZone::Chromecast {
            name: name.to_string(),
            host: host.to_string(),
            port,
            usn,
        };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }
}
