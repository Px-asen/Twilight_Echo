//! LAN Remote Control static web asset resolution, exact `resources/remote/remote.js`
//! browse/state schemas, canonical Core RPC bridge, LAN URL/QR helpers, and mDNS advertiser lifecycle.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use serde_json::{Value, json};
use twilight_bridge::{
    CoreDiscoveryAdvertiser, PlayerRemoteCommand, RemoteBrowseRequest, RemoteBrowseView,
    RemoteServerMode,
};

use crate::error::{CoreError, CoreResult};
use crate::hub::hub_zones::{
    GroupAutoMixMode, LOCAL_ZONE_ID, SyncGroupCreateMember, SyncGroupCreateRequest,
    ZoneDspPatch, ZoneHandoffRequest, ZoneTransportCommand, discover_lan_ipv4_addresses,
};
use crate::hub::{ActiveAudioZone, TwilightRuntime, UnifiedSearchOptions, now_epoch_ms};
use crate::playback::{PlaybackCoordinatorState, PlaybackTransportState};
use crate::settings::PlaybackOrderMode;

#[path = "remote_protocol.rs"]
pub(super) mod protocol;

impl TwilightRuntime {
    /// Customize the existing listener without creating a second media/session owner.
    pub async fn control_remote_listener<R>(&self, f: impl FnOnce(&twilight_bridge::RemoteHttpServer) -> R) -> Option<R> {
        let listener = self.zones.remote_server.lock().await;
        listener.as_ref().map(f)
    }

    /// A headless local session has no DAC callback. Consume real decoded PCM at
    /// the host's cadence while keeping Bridge/Cast/group receivers in charge of their own clocks.
    pub async fn tick_headless_playback(&self, frames: usize, now_ms: i64) -> CoreResult<()> {
        if !self.config.headless { return Ok(()); }
        let _cast = self.zones.cast_lane.lock().await;
        let host = self.zones.bridge_host.lock().await;
        let local = matches!(self.zones.active_zone(), ActiveAudioZone::Local) && !host.main_output_bridge;
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            if local { app.playback().consume_headless_pcm(frames)?; }
            app.playback().tick(now_ms).map(|_| ())
        }).await.map_err(|error| CoreError::Conflict(error.to_string()))?
    }
}


#[cfg(test)]
mod zone_dsp_boundary_tests {
    use super::*;
    #[test]
    fn remote_zone_dsp_keeps_controls_without_exporting_rack_paths(){
        let scene:tae::DspScene=serde_json::from_value(json!({"id":"safe-scene","name":"Room","graph":{"version":1,"enabled":true,"nodes":[{"id":"ir","type":"convolver","enabled":true,"params":{"impulseResponsePath":"private-test-path.wav"}}]}})).unwrap();
        let cfg=crate::hub::hub_zones::ZoneDspConfig{processing:Some(tae::AudioProcessingSettings{convolver_ir_path:"private-test-path.wav".into(),..Default::default()}),graph:Some(scene.graph.clone()),scenes:vec![scene],..Default::default()};
        let wire=cfg.remote_view();let encoded=wire.to_string();assert!(!encoded.contains("private-test-path"));assert!(wire.get("graph").is_none()&&wire["scenes"][0].get("graph").is_none());assert_eq!(wire["scenes"][0]["id"],"safe-scene");assert_eq!(wire["dspEnabled"],cfg.dsp_enabled);assert_eq!(wire["processing"]["eqPreamp"],0.);
    }
}

/// Resolves the default `resources/remote` directory containing `index.html`, `remote.css`, and `remote.js`.
pub fn resolve_default_remote_static_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources").join("remote"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("resources").join("remote"));
            if let Some(grand) = parent.parent() {
                candidates.push(grand.join("resources").join("remote"));
            }
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/remote"));
    candidates.push(PathBuf::from("resources/remote"));
    candidates
        .into_iter()
        .find(|dir| dir.join("index.html").is_file())
}

/// Builds reachable HTTP URLs for the listening LAN Remote socket (`http://<lan_ip>:<port>` or `http://127.0.0.1:<port>`).
pub fn build_remote_urls(bind_addr: SocketAddr) -> Vec<String> {
    let port = bind_addr.port();
    let mut urls = Vec::new();
    match bind_addr.ip() {
        IpAddr::V4(v4) if v4.is_loopback() => {
            urls.push(format!("http://127.0.0.1:{port}"));
        }
        IpAddr::V4(v4) if v4.is_unspecified() => {
            for lan in discover_lan_ipv4_addresses() {
                let u = format!("http://{lan}:{port}");
                if !urls.contains(&u) {
                    urls.push(u);
                }
            }
            if urls.is_empty() {
                urls.push(format!("http://127.0.0.1:{port}"));
            }
        }
        IpAddr::V4(v4) => {
            urls.push(format!("http://{v4}:{port}"));
        }
        IpAddr::V6(v6) if v6.is_loopback() => {
            urls.push(format!("http://127.0.0.1:{port}"));
        }
        IpAddr::V6(_) => {
            for lan in discover_lan_ipv4_addresses() {
                let u = format!("http://{lan}:{port}");
                if !urls.contains(&u) {
                    urls.push(u);
                }
            }
            if urls.is_empty() {
                urls.push(format!("http://127.0.0.1:{port}"));
            }
        }
    }
    urls
}

/// Renders a crisp framed PNG QR code `data:image/png;base64,...` for the primary remote URL.
pub fn build_remote_qr_data_uri(url: &str) -> Option<String> {
    if url.trim().is_empty() {
        return None;
    }
    twilight_plugins::ncm::crypto::render_framed_qr_png_data_uri(url, 6).ok()
}

pub(crate) fn parse_play_mode_wire_v2(raw: &str) -> CoreResult<PlaybackOrderMode> {
    match raw.trim() {
        "sequential" | "sequence" => Ok(PlaybackOrderMode::Sequential),
        "listLoop" | "loop" => Ok(PlaybackOrderMode::ListLoop),
        "repeat" | "repeatOne" | "single" => Ok(PlaybackOrderMode::Repeat),
        "shuffle" => Ok(PlaybackOrderMode::Shuffle),
        "heart" => Ok(PlaybackOrderMode::Heart),
        other => Err(CoreError::InvalidArgument(format!(
            "unsupported playMode `{other}`"
        ))),
    }
}

pub(crate) fn build_player_state_json_v2(
    state: &PlaybackCoordinatorState,
    active_zone: &ActiveAudioZone,
) -> Value {
    let cur = state.window.as_ref().and_then(|w| w.current.as_ref());
    let (track_id, title, artist, album, cover_url) = match cur {
        Some(entry) => {
            if let Some(ref tr) = entry.track {
                (
                    entry.track_id.clone(),
                    tr.title.clone(),
                    tr.artist.clone(),
                    tr.album.clone(),
                    None::<String>,
                )
            } else if let Some(val) = entry
                .snapshot_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
            {
                let cov = val
                    .get("coverDataUrl")
                    .or_else(|| val.get("coverUrl"))
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("data:image/"))
                    .map(ToString::to_string);
                (
                    entry.track_id.clone(),
                    val.get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    val.get("artist")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    val.get("album")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    cov,
                )
            } else {
                (
                    entry.track_id.clone(),
                    String::new(),
                    String::new(),
                    String::new(),
                    None,
                )
            }
        }
        None => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            None,
        ),
    };

    let (queue_index, queue_length, queue_revision) = state
        .window
        .as_ref()
        .map(|w| (w.queue.index, w.queue.total, w.queue.revision))
        .unwrap_or((-1, 0, 0));

    // A selected but non-playing recording is paused on the three-state web wire.
    let state_str=if state.clock.state==PlaybackTransportState::Playing{"playing"}else if cur.is_some(){"paused"}else{"stopped"};

    // Exact Electron wire values (`resources/remote/index.html` <select id="play-mode">):
    // sequence | loop | single | shuffle
    let play_mode_str = match state.play_mode {
        PlaybackOrderMode::Sequential => "sequence",
        PlaybackOrderMode::ListLoop => "loop",
        PlaybackOrderMode::Repeat => "single",
        PlaybackOrderMode::Shuffle => "shuffle",
        PlaybackOrderMode::Heart => "sequence",
    };

    let is_live = track_id.starts_with("radio:")
        || (state.clock.duration <= 0.0 && cur.is_some());
    let cast_target = match active_zone {
        ActiveAudioZone::Dlna { device } => Some(device.friendly_name.clone()),
        ActiveAudioZone::Chromecast { name, .. } => Some(name.clone()),
        ActiveAudioZone::Bridge { device_name, .. } => device_name.clone(),
        ActiveAudioZone::SyncGroup { group_name, .. } => Some(group_name.clone()),
        ActiveAudioZone::Local => None,
    };

    json!({
        "isPlaying": state.clock.state == PlaybackTransportState::Playing,
        "state": state_str,
        "trackId": track_id,
        "title": title,
        "artist": artist,
        "album": album,
        "position": state.clock.position,
        "duration": state.clock.duration,
        "volume": state.volume,
        "muted": state.volume <= 0.0,
        "queueIndex": queue_index,
        "queueLength": queue_length,
        "queueRevision": queue_revision,
        "coverUrl": cover_url,
        "isLive": is_live,
        "castTarget": cast_target,
        "playMode": play_mode_str,
        "updatedAt": now_epoch_ms(),
        "activeZone": active_zone,
    })
}

impl TwilightRuntime {
    /// Synchronizes mDNS `CoreDiscoveryAdvertiser` cleanly:
    /// - Never opens UDP 5353 when loopback-bound (`127.0.0.1`) or in `MediaOnly` mode!
    /// - Advertises `_twilight-core._tcp.local` when `Full` mode is bound on a non-loopback interface.
    pub(crate) async fn sync_remote_discovery_advertiser(&self) {
        let info = {
            let slot = self.zones.remote_server.lock().await;
            slot.as_ref().map(|srv| {
                let (name, mode, _) = srv.status();
                (
                    srv.local_addr(),
                    srv.server_id(),
                    name,
                    mode,
                    srv.tls_fingerprint().is_some(),
                )
            })
        };

        let mut adv_slot = self.zones.discovery_advertiser.lock().await;
        if let Some(mut existing) = adv_slot.take() {
            existing.stop();
        }

        let locale = self.app.resolved_locale();
        let Some((addr, server_id, name, mode, has_tls)) = info else {
            *self.zones.discovery_status.write() =
                crate::i18n::pick(locale, "未启动", "Not started").to_string();
            *self.zones.discovery_error.write() = None;
            return;
        };

        if mode != RemoteServerMode::Full {
            *self.zones.discovery_status.write() =
                crate::i18n::pick(locale, "仅媒体服务", "Media service only").to_string();
            *self.zones.discovery_error.write() = None;
            return;
        }

        if addr.ip().is_loopback() {
            *self.zones.discovery_status.write() = crate::i18n::pick(
                locale,
                "仅本机回环监听（未发布 mDNS）",
                "Loopback only (mDNS not advertised)",
            )
            .to_string();
            *self.zones.discovery_error.write() = None;
            return;
        }

        let advertised_ipv4 = match addr.ip() {
            IpAddr::V4(v4) if !v4.is_unspecified() => v4,
            _ => discover_lan_ipv4_addresses()
                .first()
                .copied()
                .unwrap_or(Ipv4Addr::LOCALHOST),
        };
        let pairing_mode = if has_tls { "approval-v2" } else { "approval-v1" }.to_string();

        match CoreDiscoveryAdvertiser::start(
            server_id,
            name,
            addr.port(),
            pairing_mode,
            advertised_ipv4,
        ) {
            Ok(adv) => {
                *adv_slot = Some(adv);
                *self.zones.discovery_status.write() = match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("局域网发现已发布 (mDNS · {advertised_ipv4})")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("LAN discovery published (mDNS · {advertised_ipv4})")
                    }
                };
                *self.zones.discovery_error.write() = None;
            }
            Err(err) => {
                *self.zones.discovery_status.write() = crate::i18n::pick(
                    locale,
                    "局域网发现不可用（仍可通过地址连接）",
                    "LAN discovery unavailable (still reachable by address)",
                )
                .to_string();
                *self.zones.discovery_error.write() = Some(err.to_string());
            }
        }
    }

    /// Revokes one trusted mobile device (closing its SSE stream & revoking its phone media streams immediately).
    pub async fn revoke_remote_device(&self, device_id: &str) -> CoreResult<()> {
        let slot = self.zones.remote_server.lock().await;
        let server = slot
            .as_ref()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "远控服务未启动",
                        "Remote control server is not running",
                    )
                    .into(),
                )
            })?;
        server.revoke_device(Some(device_id));
        Ok(())
    }

    /// Exact `resources/remote/remote.js` `/api/browse` implementation for `library`, `playlists`, and `queue`.
    pub(crate) fn handle_remote_browse_v2(&self, req: RemoteBrowseRequest) -> CoreResult<Value> {
        self.browse_page(req,false)
    }
    pub(super) fn browse_page(&self,req:RemoteBrowseRequest,web:bool)->CoreResult<Value>{
        let limit = req.limit.clamp(1, 100);
        let search = (!req.query.trim().is_empty()).then(|| req.query.trim().to_string());
        let db = self.app.db();
        match req.view {
            RemoteBrowseView::Library | RemoteBrowseView::Playlists => self.remote_catalog(&req),
            RemoteBrowseView::Queue => {
                let Some(win) = self.app.playback().snapshot().window else {
                    return Ok(json!({
                        "offset": 0,
                        "limit": limit,
                        "total": 0,
                        "revision": 0,
                        "index": -1,
                        "items": [],
                    }));
                };
                let mut page=twilight_db::queue::read_remote_queue_page(db,&win.queue.id,req.offset,limit,search.as_deref())?;
                if web && let Some(revision)=page["revision"].as_i64(){
                    page["revision"]=self.web_queue_stamp.lock().publish(&win.queue.id,revision).into();
                }
                Ok(page)
            }
        }
    }

    /// Handles `/api/core/rpc` supporting ALL Electron canonical names with structured
    /// `{ ok, requestId, result | error }` envelopes while preserving backward-compat `player.*` callers.
    pub async fn handle_remote_core_rpc_v2(
        &self,
        body: Value,
        principal: Option<String>,
        encrypted: bool,
    ) -> CoreResult<Value> {
        if protocol::is_envelope(&body) {
            return Ok(self.handle_remote_protocol(body, principal.as_deref(), encrypted).await);
        }
        let request_id = body
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let method = body
            .get("name")
            .or_else(|| body.get("method"))
            .or_else(|| body.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let params = body
            .get("params")
            .or_else(|| body.get("payload"))
            .cloned()
            .or_else(|| {
                body.get("args")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first().cloned())
            })
            .unwrap_or(Value::Null);

        if method == "providers.session" && !encrypted {
            return Err(CoreError::Bridge(
                twilight_bridge::BridgeError::Unauthorized("tls_required".into()),
            ));
        }

        // Preserve exact flat backward-compat shape for legacy `player.*` / `zones.getActive` callers.
        match method {
            "player.getState" => {
                let mut st = build_player_state_json_v2(
                    &self.app.playback().snapshot(),
                    &self.zones.active_zone(),
                );
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("ok".into(), json!(true));
                    obj.insert("requestId".into(), json!(request_id));
                }
                return Ok(st);
            }
            "player.play" => {
                self.execute_remote_command(PlayerRemoteCommand::Play).await?;
                return Ok(json!({ "ok": true, "requestId": request_id }));
            }
            "player.pause" => {
                self.execute_remote_command(PlayerRemoteCommand::Pause).await?;
                return Ok(json!({ "ok": true, "requestId": request_id }));
            }
            "player.next" => {
                self.execute_remote_command(PlayerRemoteCommand::Next).await?;
                return Ok(json!({ "ok": true, "requestId": request_id }));
            }
            "player.previous" => {
                self.execute_remote_command(PlayerRemoteCommand::Previous)
                    .await?;
                return Ok(json!({ "ok": true, "requestId": request_id }));
            }
            "player.seek" => {
                let sec = params
                    .get("positionSeconds")
                    .or_else(|| body.get("positionSeconds"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                self.execute_remote_command(PlayerRemoteCommand::Seek {
                    position_seconds: sec,
                })
                .await?;
                return Ok(json!({ "ok": true, "requestId": request_id }));
            }
            "zones.getActive" => {
                return Ok(serde_json::to_value(self.zones.active_zone())?);
            }
            "zones.listSyncGroups" => {
                return Ok(serde_json::to_value(self.zones.list_sync_groups())?);
            }
            "plugins.list" => {
                return Ok(serde_json::to_value(self.list_plugins().await)?);
            }
            "library.search" => {
                let query = params
                    .get("query")
                    .or_else(|| body.get("query"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                let res = self
                    .search_unified(&UnifiedSearchOptions {
                        query,
                        local_limit: limit,
                        network_limit: limit,
                        radio_limit: 20,
                        podcast_limit: 20,
                        provider_limit: 20,
                        include_radio_browser: false,
                        provider_ids: None,
                    })
                    .await?;
                return Ok(serde_json::to_value(res)?);
            }
            _ => {}
        }

        let outcome: CoreResult<Value> = match method {
            "core.getSnapshot" | "state.snapshot" => {
                let player = build_player_state_json_v2(
                    &self.app.playback().snapshot(),
                    &self.zones.active_zone(),
                );
                let zones = self.list_zones().await;
                let groups = self.list_sync_groups_detailed().await;
                Ok(json!({
                    "playback": player,
                    "zones": zones,
                    "groups": groups,
                }))
            }
            "playback.play" => {
                self.execute_remote_command(PlayerRemoteCommand::Play).await?;
                Ok(json!({ "ok": true }))
            }
            "playback.pause" | "playback.stop" => {
                self.execute_remote_command(PlayerRemoteCommand::Pause).await?;
                Ok(json!({ "ok": true }))
            }
            "playback.next" => {
                self.execute_remote_command(PlayerRemoteCommand::Next).await?;
                Ok(json!({ "ok": true }))
            }
            "playback.previous" => {
                self.execute_remote_command(PlayerRemoteCommand::Previous)
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "playback.seek" => {
                let sec = params
                    .get("positionSeconds")
                    .or_else(|| params.get("seconds"))
                    .or_else(|| params.get("position"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                self.execute_remote_command(PlayerRemoteCommand::Seek {
                    position_seconds: sec,
                })
                .await?;
                Ok(json!({ "ok": true }))
            }
            "playback.setVolume" => {
                let vol = params
                    .get("volume")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.75);
                self.execute_remote_command(PlayerRemoteCommand::SetVolume { volume: vol })
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "playback.setPlayMode" => {
                let mode = params
                    .get("mode")
                    .or_else(|| params.get("playMode"))
                    .and_then(Value::as_str)
                    .unwrap_or("sequence")
                    .to_string();
                self.execute_remote_command(PlayerRemoteCommand::SetPlayMode { mode })
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "playback.selectQueueIndex" => {
                let index = params.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let revision = params
                    .get("revision")
                    .and_then(Value::as_u64)
                    .unwrap_or_else(|| {
                        self.app
                            .playback()
                            .snapshot()
                            .window
                            .map_or(0, |w| w.queue.revision.max(0) as u64)
                    });
                self.execute_remote_command(PlayerRemoteCommand::JumpQueue { index, revision })
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "playback.getQueueWindow" | "queue.page" => {
                let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse_v2(RemoteBrowseRequest {
                    view: RemoteBrowseView::Queue,
                    query: String::new(),
                    offset,
                    limit,
                    playlist_id: None,
                })
            }
            "search.songs" => {
                let query = params
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse_v2(RemoteBrowseRequest {
                    view: RemoteBrowseView::Library,
                    query,
                    offset,
                    limit,
                    playlist_id: None,
                })
            }
            "playlists.list" => {
                let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse_v2(RemoteBrowseRequest {
                    view: RemoteBrowseView::Playlists,
                    query: params
                        .get("query")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    offset,
                    limit,
                    playlist_id: params
                        .get("playlistId")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                })
            }
            "zones.list" => Ok(serde_json::to_value(self.list_zones().await)?),
            "zones.state" => Ok(serde_json::to_value(self.bridge_host_snapshot().await)?),
            "zones.select" => {
                if let Some(output_id) = params.get("outputId").and_then(Value::as_str) {
                    let st = self
                        .select_main_session_output(output_id == "bridge")
                        .await?;
                    Ok(serde_json::to_value(st)?)
                } else {
                    let zone_id = params
                        .get("zoneId")
                        .and_then(Value::as_str)
                        .unwrap_or(LOCAL_ZONE_ID);
                    self.select_zone(zone_id).await?;
                    Ok(json!({ "selected": zone_id }))
                }
            }
            "zones.transport" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let cmd = parse_zone_transport_rpc(&params)?;
                self.zone_transport(zone_id, cmd).await?;
                Ok(json!({ "ok": true }))
            }
            "zones.handoff" => {
                let source_zone_id = params
                    .get("sourceZoneId")
                    .or_else(|| params.get("source").and_then(|s| s.get("zoneId")))
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing sourceZoneId"))?
                    .to_string();
                let target_zone_id = params
                    .get("targetZoneId")
                    .or_else(|| params.get("target").and_then(|t| t.get("zoneId")))
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing targetZoneId"))?
                    .to_string();
                let replace_existing = params
                    .get("replace")
                    .or_else(|| params.get("replaceExisting"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let resume_playback = params
                    .get("resume")
                    .or_else(|| params.get("resumePlayback"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.handoff_zone(ZoneHandoffRequest {
                    source_zone_id,
                    target_zone_id,
                    replace_existing,
                    resume_playback,
                })
                .await?;
                Ok(json!({ "ok": true }))
            }
            "zones.signalPath" | "audio.signalPath" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let path = self.zone_signal_path(zone_id).await?;
                Ok(serde_json::to_value(path)?)
            }
            "zones.dsp" | "audio.dsp" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let dsp = self.zone_dsp_snapshot(zone_id)?;
                Ok(dsp.remote_view())
            }
            "zones.dsp.edit" | "audio.dsp.edit" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let edit=params.get("edit").unwrap_or(&params);
                let dsp=match edit.get("kind").and_then(Value::as_str) {
                    Some("apply")=>self.zone_dsp_apply_scene(zone_id,edit.get("id").and_then(Value::as_str).map(str::to_owned)).await?,
                    _=>{let mut settings=edit.get("settings").cloned().unwrap_or_else(||edit.clone());
                        if let Some(value)=settings.get("eqPreamp").cloned(){settings["eqPreampDb"]=value;}
                        let patch:ZoneDspPatch=serde_json::from_value(settings)?;self.zone_dsp_update(zone_id,patch).await?}
                };
                Ok(dsp.remote_view())
            }
            "zones.queue.load" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let query = params.get("query").and_then(Value::as_str).unwrap_or("");
                let count = self.zone_load_queue_from_query(zone_id, query).await?;
                Ok(json!({ "loaded": count }))
            }
            "zones.queue.page" => {
                let zone_id = params
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                if zone_id == LOCAL_ZONE_ID {
                    let mut page = self.handle_remote_browse_v2(RemoteBrowseRequest {
                        view: RemoteBrowseView::Queue,
                        query: String::new(),
                        offset,
                        limit,
                        playlist_id: None,
                    })?;
                    if let Some(obj) = page.as_object_mut() {
                        obj.insert("zoneId".into(), json!(LOCAL_ZONE_ID));
                    }
                    Ok(page)
                } else {
                    self.zone_queue_page(zone_id, offset, limit)
                }
            }
            "providers.session" => {
                // Strictly gated on `encrypted == true` above. Return sanitized login status only
                // (`{ providers: [{ id, name, loggedIn }] }`) with ZERO cookies or credentials.
                let providers = self.list_providers().await;
                let mut sanitized = Vec::with_capacity(providers.len());
                for p in providers {
                    let logged_in = if p
                        .capabilities
                        .contains(&twilight_plugins::types::TwilightMediaProviderCapability::Login)
                    {
                        if p.supported_methods.iter().any(|m| m == "checkLogin") {
                            self.plugin_manager
                                .invoke_provider(&p.plugin_id, &p.id, "checkLogin", &[], None)
                                .await
                                .ok()
                                .and_then(|v| v.get("loggedIn").and_then(Value::as_bool))
                                .unwrap_or(false)
                        } else {
                            false
                        }
                    } else {
                        true
                    };
                    sanitized.push(json!({
                        "id": p.id,
                        "name": p.name,
                        "loggedIn": logged_in,
                    }));
                }
                Ok(json!({ "providers": sanitized }))
            }
            "groups.list" => {
                let groups = self.list_sync_groups_detailed().await;
                Ok(json!({ "groups": groups }))
            }
            "groups.create" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let source_zone_id = params
                    .get("sourceZoneId")
                    .or_else(|| params.get("source").and_then(|s| s.get("zoneId")))
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID)
                    .to_string();
                let members: Vec<SyncGroupCreateMember> = params
                    .get("members")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|m| {
                                let zid = m
                                    .get("zoneId")
                                    .and_then(Value::as_str)
                                    .or_else(|| m.as_str())?
                                    .to_string();
                                let delay = m
                                    .get("downstreamDelayMs")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.0);
                                Some(SyncGroupCreateMember {
                                    zone_id: zid,
                                    downstream_delay_ms: delay,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let created = self
                    .create_sync_group(SyncGroupCreateRequest {
                        name,
                        members,
                        source_zone_id,
                    })
                    .await?;
                Ok(serde_json::to_value(created)?)
            }
            "groups.remove" => {
                let group_id = params
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing groupId"))?;
                self.dissolve_sync_group(group_id).await?;
                Ok(json!({ "removed": true }))
            }
            "groups.transport" => {
                let group_id = params
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing groupId"))?;
                let cmd = parse_zone_transport_rpc(&params)?;
                self.group_transport(group_id, cmd).await?;
                Ok(json!({ "ok": true }))
            }
            "groups.signalPath" => {
                let group_id = params
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing groupId"))?;
                let member_id = params
                    .get("memberZoneId")
                    .or_else(|| params.get("zoneId"))
                    .and_then(Value::as_str);
                let path = self.group_signal_path(group_id, member_id).await?;
                Ok(serde_json::to_value(path)?)
            }
            "groups.settings.edit" => {
                let group_id = params
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing groupId"))?;
                let mode_str = params
                    .get("autoMixMode")
                    .or_else(|| params.get("mode"))
                    .and_then(Value::as_str)
                    .unwrap_or("off");
                let mode = GroupAutoMixMode::parse_wire(mode_str)?;
                let updated = self.set_group_automix(group_id, mode).await?;
                Ok(serde_json::to_value(updated)?)
            }
            "bridge.invitation" => {
                let host = self.bridge_host_snapshot().await;
                Ok(json!({ "invitation": host.invitation_uri }))
            }
            "bridge.host" => {
                let enabled = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if enabled {
                    if let Some(fmt) = params.get("wireFormat").and_then(Value::as_str) {
                        let _ = self.set_bridge_host_format(fmt).await;
                    }
                    if let Some(ch) = params.get("channels").and_then(Value::as_u64) {
                        let _ = self.set_bridge_host_channels(ch as u8).await;
                    }
                    if let Some(sr) = params.get("sampleRate").and_then(Value::as_u64) {
                        let _ = self.set_bridge_host_rate(sr as u32).await;
                    }
                }
                let st = self.toggle_bridge_host(enabled).await?;
                Ok(serde_json::to_value(st)?)
            }
            "bridge.connect" => {
                let uri = params
                    .get("invitation")
                    .or_else(|| params.get("uri"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::invalid_arg("missing invitation"))?;
                let st = self.connect_main_session_bridge(uri).await?;
                Ok(serde_json::to_value(st)?)
            }
            other => Err(CoreError::NotFound(format!(
                "unsupported core RPC method `{other}`"
            ))),
        };

        match outcome {
            Ok(result) => Ok(json!({
                "ok": true,
                "requestId": request_id,
                "result": result,
            })),
            Err(err) => {
                let code = match &err {
                    CoreError::InvalidArgument(_) => "INVALID_ARGUMENT",
                    CoreError::NotFound(_) => "NOT_FOUND",
                    CoreError::Conflict(_) => "CONFLICT",
                    _ => "INTERNAL_ERROR",
                };
                Ok(json!({
                    "ok": false,
                    "requestId": request_id,
                    "error": {
                        "code": code,
                        "message": err.to_string(),
                    }
                }))
            }
        }
    }
}

fn parse_zone_transport_rpc(params: &Value) -> CoreResult<ZoneTransportCommand> {
    let action = params
        .get("action")
        .or_else(|| params.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match action {
        "playPause" => Ok(ZoneTransportCommand::PlayPause),
        "play" => Ok(ZoneTransportCommand::Play),
        "pause" | "stop" => Ok(ZoneTransportCommand::Pause),
        "previous" | "prev" => Ok(ZoneTransportCommand::Previous),
        "next" => Ok(ZoneTransportCommand::Next),
        "setVolume" | "volume" => {
            let v = params.get("volume").and_then(Value::as_f64).unwrap_or(0.75) as f32;
            Ok(ZoneTransportCommand::SetVolume(v))
        }
        "seek" => {
            let sec = params
                .get("positionSeconds")
                .or_else(|| params.get("position"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            Ok(ZoneTransportCommand::Seek(sec))
        }
        other => Err(CoreError::invalid_arg(format!(
            "unsupported zone transport action `{other}`"
        ))),
    }
}

