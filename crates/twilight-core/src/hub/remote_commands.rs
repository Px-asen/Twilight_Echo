use super::*;

impl TwilightRuntime {
    /// Executes a [`PlayerRemoteCommand`] across [`PlaybackCoordinator`] + active Cast zone.
    pub async fn execute_remote_command(&self, cmd: PlayerRemoteCommand) -> CoreResult<()> {
        if self.managed_cast_transport(&cmd).await? {
            self.refresh_remote_snapshot().await;
            return Ok(());
        }
        let runtime = self
            .weak
            .upgrade()
            .ok_or_else(|| CoreError::Conflict("Core 已关闭".into()))?;
        let native = cmd.clone();
        let applied =
            tokio::task::spawn_blocking(move || runtime.execute_remote_native_command(native))
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
        match cmd {
            PlayerRemoteCommand::Play => {
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.play(device).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.play().await;
                }
            }
            PlayerRemoteCommand::Pause => {
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.pause(device).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.pause().await;
                }
            }
            PlayerRemoteCommand::Seek { position_seconds } => {
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.seek(device, position_seconds).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.seek(position_seconds).await;
                }
            }
            PlayerRemoteCommand::SetVolume { .. } => {
                let volume = applied.unwrap();
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.set_volume(device, volume).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.set_volume(volume).await;
                }
            }
            _ => {}
        }
        self.refresh_remote_snapshot().await;
        Ok(())
    }
    fn execute_remote_native_command(&self, cmd: PlayerRemoteCommand) -> CoreResult<Option<f64>> {
        match cmd {
            PlayerRemoteCommand::PlayPause => {
                let is_playing =
                    self.app.playback().snapshot().clock.state == PlaybackTransportState::Playing;
                if is_playing {
                    self.app.playback().pause()?;
                } else {
                    self.app.playback().play()?;
                }
            }
            PlayerRemoteCommand::Play => {
                self.app.playback().play()?;
            }
            PlayerRemoteCommand::Pause => {
                self.app.playback().pause()?;
            }
            PlayerRemoteCommand::Previous => {
                self.app.playback().previous(true)?;
            }
            PlayerRemoteCommand::Next => {
                self.app.playback().next(true)?;
            }
            PlayerRemoteCommand::Seek { position_seconds } => {
                self.app.playback().seek(position_seconds)?;
            }
            PlayerRemoteCommand::SetVolume { volume } => {
                let applied = self.app.playback().set_volume(volume)?;
                return Ok(Some(applied));
            }
            PlayerRemoteCommand::JumpQueue { index, revision } => {
                self.app
                    .playback()
                    .jump_to_queue_index(index, Some(revision as i64), true)?;
            }
            PlayerRemoteCommand::RemoveQueue { index, revision } => {
                self.app
                    .playback()
                    .remove_queue_index(index, Some(revision as i64))?;
            }
            PlayerRemoteCommand::PlayTrack { id } => {
                let _ = get_track_by_id(self.app.db(), &id)?
                    .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                let mode = self.app.playback().snapshot().play_mode;
                self.app.playback().load_tracks(
                    &[QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    }],
                    0,
                    mode,
                    "remote",
                    true,
                )?;
            }
            PlayerRemoteCommand::EnqueueTrack { id } => {
                let _ = get_track_by_id(self.app.db(), &id)?
                    .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                self.app.playback().enqueue_items(
                    &[QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    }],
                    false,
                )?;
            }
            PlayerRemoteCommand::SetPlayMode { mode } => {
                let parsed = remote_bridge::parse_play_mode_wire_v2(&mode)?;
                self.app.playback().set_play_mode(parsed)?;
            }
        }
        Ok(None)
    }

    /// Pushes current playback + active zone state to connected LAN Remote SSE subscribers.
    pub async fn refresh_remote_snapshot(&self) {
        if self.zones.remote_server.lock().await.is_none() {
            return;
        }
        if let Ok(mut state) = self.remote_plugins.try_lock() {
            state.expire();
        }
        if let Ok(mut state) = self.remote_dsp.try_lock() {
            state.expire();
        }
        let state = self.app.playback().snapshot();
        let mut snap = remote_bridge::build_player_state_json_v2(&state, &self.zones.active_zone());
        snap["coverUrl"] = self.remote_artwork.preview(&state, self).await.into();
        if let Some(w) = &state.window {
            snap["queueRevision"] = self
                .web_queue_stamp
                .lock()
                .publish(&w.queue.id, w.queue.revision)
                .into();
        }
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.update_snapshot(snap);
            if let Ok(snapshot) = self.remote_protocol_snapshot_async().await {
                srv.update_core_snapshot(snapshot);
            }
        }
    }

    pub(super) fn handle_remote_browse(&self, req: RemoteBrowseRequest) -> CoreResult<Value> {
        self.browse_page(req, true)
    }

    pub(super) async fn handle_remote_core_rpc(
        &self,
        body: Value,
        principal: Option<String>,
        encrypted: bool,
    ) -> CoreResult<Value> {
        self.handle_remote_core_rpc_v2(body, principal, encrypted)
            .await
    }
}
