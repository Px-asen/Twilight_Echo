use super::*;

/// Observations taken from the running LAN server. Configuration alone is not a listener.
#[derive(Clone, Debug)]
pub struct RemoteListenerSnapshot {
    pub paired: bool,
    pub address: SocketAddr,
    pub name: String,
    pub full_control: bool,
    pub clients: usize,
    pub pin: String,
    pub pending: Vec<twilight_bridge::RemotePairingRequest>,
    pub trusted: Vec<twilight_bridge::RemoteTrustedDevice>,
    pub urls: Vec<String>,
    pub qr_data_uri: Option<String>,
    pub discovery_status: String,
    pub discovery_error: Option<String>,
    pub server_id: String,
    pub tls_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteEnsureAction {
    AlreadyFull,
    PromotedFromMediaOnly,
    StartedFresh,
}

impl TwilightRuntime {
    /// Starts the embedded [`RemoteHttpServer`] wired directly to playback commands, SQLite browse,
    /// core RPC dispatch, and SSE state snapshots.
    pub async fn start_remote_server(
        self: &Arc<Self>,
        mut config: RemoteHttpServerConfig,
    ) -> CoreResult<SocketAddr> {
        let locale = self.app.resolved_locale();
        if self.zones.cast_lease.lock().is_some() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先停止投送，再替换媒体服务器",
                    "Stop casting before replacing the media server",
                )
                .into(),
            ));
        }
        if config.server_name.trim().is_empty() {
            config.server_name = self.config.remote_server_name.clone();
        }
        if config.trust_store_path.is_none() {
            config.trust_store_path = self.config.remote_trust_store_path.clone().or_else(|| {
                Some(
                    self.config
                        .paths
                        .data_dir
                        .join("remote-trusted-devices.json"),
                )
            });
        }
        if config.static_root.is_none() {
            config.static_root = self
                .config
                .remote_static_root
                .clone()
                .or_else(resolve_default_remote_static_root);
        }

        let mut server = RemoteHttpServer::start(config).await?;
        let local_addr = server.local_addr();

        let rt_cmd = Arc::clone(self);
        server.set_command_handler(Arc::new(move |cmd| {
            let rt = Arc::clone(&rt_cmd);
            Box::pin(async move {
                rt.web_remote_command(cmd)
                    .await
                    .map_err(core_to_bridge_error)
            })
        }));

        let rt_browse = Arc::clone(self);
        server.set_browse_handler(Arc::new(move |req| {
            let rt = Arc::clone(&rt_browse);
            Box::pin(async move {
                tokio::task::spawn_blocking(move || {
                    rt.handle_remote_browse(req).map_err(core_to_bridge_error)
                })
                .await
                .map_err(|e| BridgeError::Protocol(e.to_string()))?
            })
        }));

        let rt_rpc = Arc::clone(self);
        let rpc_handler: RemoteCoreRpcHandler = Arc::new(move |body, principal, encrypted| {
            let rt = Arc::clone(&rt_rpc);
            Box::pin(async move {
                rt.handle_remote_core_rpc(body, principal, encrypted)
                    .await
                    .map_err(core_to_bridge_error)
            })
        });
        server.set_core_rpc_handler(rpc_handler);
        let weak = Arc::downgrade(self);
        server.set_revoke_handler(Arc::new(move |owner| {
            if let Some(rt) = weak.upgrade() {
                tokio::spawn(async move {
                    let mut plugins = rt.remote_plugins.lock().await;
                    if let Some(owner) = owner.as_deref() {
                        plugins.disconnect(owner)
                    } else {
                        plugins.clear()
                    }
                    drop(plugins);
                    let mut dsp = rt.remote_dsp.lock().await;
                    if let Some(owner) = owner.as_deref() {
                        dsp.disconnect(owner)
                    } else {
                        dsp.clear()
                    }
                });
            }
        }));
        remote_bridge::protocol::configure_capabilities(&server);

        {
            let mut slot = self.zones.remote_server.lock().await;
            if self.zones.cast_lease.lock().is_some() {
                drop(slot);
                server.shutdown().await;
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "媒体服务已在投送中",
                        "Media server is already casting",
                    )
                    .into(),
                ));
            }
            if let Some(mut old) = slot.take() {
                old.shutdown().await;
            }
            *slot = Some(server);
        }
        self.sync_remote_discovery_advertiser().await;
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(local_addr)
    }

    pub async fn remote_listener_snapshot(&self) -> Option<RemoteListenerSnapshot> {
        let slot = self.zones.remote_server.lock().await;
        let srv = slot.as_ref()?;
        let (name, mode, clients) = srv.status();
        let full_control = mode == twilight_bridge::RemoteServerMode::Full;
        let addr = srv.local_addr();
        let urls = if full_control {
            build_remote_urls(addr)
        } else {
            Vec::new()
        };
        let qr_data_uri = urls
            .first()
            .and_then(|primary| build_remote_qr_data_uri(primary));
        let discovery_status = self.zones.discovery_status.read().clone();
        let discovery_error = self.zones.discovery_error.read().clone();
        Some(RemoteListenerSnapshot {
            paired: srv.is_paired(),
            address: addr,
            name,
            full_control,
            clients,
            pin: srv.pin(),
            pending: srv.pairing().pending_requests(),
            trusted: srv.pairing().trusted_devices(),
            urls,
            qr_data_uri,
            discovery_status,
            discovery_error,
            server_id: srv.server_id(),
            tls_fingerprint: srv.tls_fingerprint(),
        })
    }

    pub async fn stop_remote_server(&self) {
        self.remote_views.lock().clear();
        self.remote_plugins.lock().await.clear();
        self.remote_dsp.lock().await.clear();
        if let Some(mut adv) = self.zones.discovery_advertiser.lock().await.take() {
            adv.stop();
        }
        let mut slot = self.zones.remote_server.lock().await;
        // Disabling the control server must not interrupt an active renderer's
        // media Range requests. Keep only its media surface until Cast stops.
        if self.zones.cast_lease.lock().is_some()
            && let Some(srv) = slot.as_ref()
        {
            srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);
        } else if let Some(mut server) = slot.take() {
            server.shutdown().await;
        }
        *self.zones.discovery_status.write() =
            crate::i18n::pick(self.app.resolved_locale(), "未启动", "Not started").to_string();
        *self.zones.discovery_error.write() = None;
    }

    pub fn configured_desktop_remote(&self) -> bool {
        let settings = self.app.settings().snapshot();
        settings.remote_control_enabled && settings.remote_control_native_opt_in
    }

    pub fn desktop_remote_error(&self) -> Option<String> {
        self.zones.desktop_remote_error.read().clone()
    }

    fn describe_desktop_remote_error(&self, err: &CoreError) -> String {
        match err {
            CoreError::Bridge(twilight_bridge::BridgeError::Io(io))
                if io.kind() == std::io::ErrorKind::AddrInUse =>
            {
                let port = self.app.settings().snapshot().remote_control_port;
                match self.app.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("端口 {port} 已被占用，远控未启动。释放端口后重试。")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!(
                            "Port {port} is already in use; remote control did not start. Free the port and retry."
                        )
                    }
                }
            }
            CoreError::Conflict(message) => message.clone(),
            _ => err.to_string(),
        }
    }

    async fn ensure_desktop_remote(self: &Arc<Self>) -> CoreResult<RemoteEnsureAction> {
        let existing_mode = {
            let slot = self.zones.remote_server.lock().await;
            slot.as_ref().map(|srv| {
                let (_, mode, _) = srv.status();
                (mode, srv.tls_fingerprint().is_some())
            })
        };
        if let Some((mode, has_tls)) = existing_mode {
            if mode == twilight_bridge::RemoteServerMode::Full && has_tls {
                return Ok(RemoteEnsureAction::AlreadyFull);
            }
            if has_tls {
                {
                    let slot = self.zones.remote_server.lock().await;
                    if let Some(ref srv) = *slot {
                        srv.apply_mode(twilight_bridge::RemoteServerMode::Full);
                    }
                }
                self.sync_remote_discovery_advertiser().await;
                self.refresh_remote_snapshot().await;
                self.broadcast_core_state().await;
                return Ok(RemoteEnsureAction::PromotedFromMediaOnly);
            }
            // Never silently upgrade a non-TLS MediaOnly listener to plaintext `approval-v1`:
            // cleanly restart it with desktop TLS identity so `approval-v2` is strictly preserved.
            let restart_addr = {
                let mut slot = self.zones.remote_server.lock().await;
                if let Some(mut old) = slot.take() {
                    let addr = old.local_addr();
                    old.shutdown().await;
                    Some(addr)
                } else {
                    None
                }
            };
            let tls = twilight_bridge::RemoteTlsIdentity::load_or_generate(
                &self.app.paths().data_dir.join("remote-tls.json"),
                &self.config.remote_server_name,
            )?;
            let bind_addr = restart_addr.unwrap_or_else(|| {
                (
                    self.config.desktop_remote_bind_ip,
                    self.app.settings().snapshot().remote_control_port,
                )
                    .into()
            });
            self.start_remote_server(RemoteHttpServerConfig {
                bind_addr,
                server_name: self.config.remote_server_name.clone(),
                mode: twilight_bridge::RemoteServerMode::Full,
                tls: Some(tls),
                trust_store_path: None,
                static_root: None,
                initial_pin: None,
            })
            .await?;
            return Ok(RemoteEnsureAction::PromotedFromMediaOnly);
        }
        let tls = twilight_bridge::RemoteTlsIdentity::load_or_generate(
            &self.app.paths().data_dir.join("remote-tls.json"),
            &self.config.remote_server_name,
        )?;
        self.start_remote_server(RemoteHttpServerConfig {
            bind_addr: (
                self.config.desktop_remote_bind_ip,
                self.app.settings().snapshot().remote_control_port,
            )
                .into(),
            server_name: self.config.remote_server_name.clone(),
            mode: twilight_bridge::RemoteServerMode::Full,
            tls: Some(tls),
            trust_store_path: None,
            static_root: None,
            initial_pin: None,
        })
        .await?;
        Ok(RemoteEnsureAction::StartedFresh)
    }

    /// Start only after an explicit opt-in made in this native profile.
    /// Bind failures are status for the Remote page, not failures of the music player.
    pub async fn restore_configured_remote(self: &Arc<Self>) {
        let _lane = self.zones.desktop_remote_lane.lock().await;
        if self.configured_desktop_remote() {
            let result = self.ensure_desktop_remote().await;
            *self.zones.desktop_remote_error.write() = result
                .as_ref()
                .err()
                .map(|e| self.describe_desktop_remote_error(e));
        }
    }

    pub async fn set_desktop_remote_enabled(self: &Arc<Self>, enabled: bool) -> CoreResult<()> {
        let _lane = self.zones.desktop_remote_lane.lock().await;
        let result = async {
            let action = if enabled {
                self.ensure_desktop_remote().await?
            } else {
                let cast_active = matches!(
                    self.zones.active_zone(),
                    ActiveAudioZone::Dlna { .. } | ActiveAudioZone::Chromecast { .. }
                );
                if self
                    .remote_listener_snapshot()
                    .await
                    .is_some_and(|s| s.full_control)
                {
                    if cast_active {
                        if let Some(ref srv) = *self.zones.remote_server.lock().await {
                            srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);
                        }
                        self.sync_remote_discovery_advertiser().await;
                    } else {
                        self.stop_remote_server().await;
                    }
                }
                RemoteEnsureAction::AlreadyFull
            };
            if let Err(error) = self.app.settings().update(|s| {
                s.remote_control_enabled = enabled;
                s.remote_control_native_opt_in = enabled;
            }) {
                match action {
                    RemoteEnsureAction::StartedFresh => self.stop_remote_server().await,
                    RemoteEnsureAction::PromotedFromMediaOnly => {
                        if let Some(ref srv) = *self.zones.remote_server.lock().await {
                            srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);
                        }
                        self.sync_remote_discovery_advertiser().await;
                    }
                    RemoteEnsureAction::AlreadyFull => {}
                }
                return Err(CoreError::Conflict(match (self.app.resolved_locale(), enabled) {
                    (crate::i18n::AppLocale::ZhCn, true) => format!("无法保存远控授权：{error}"),
                    (crate::i18n::AppLocale::EnUs, true) => {
                        format!("Failed to save remote control authorization: {error}")
                    }
                    (crate::i18n::AppLocale::ZhCn, false) => {
                        format!("远控已停止，但无法保存关闭设置，重启可能再次开启：{error}")
                    }
                    (crate::i18n::AppLocale::EnUs, false) => {
                        format!("Remote control stopped, but failed to save disabled setting; it may turn back on after restart: {error}")
                    }
                }));
            }
            Ok(())
        }
        .await;
        *self.zones.desktop_remote_error.write() = result
            .as_ref()
            .err()
            .map(|e| self.describe_desktop_remote_error(e));
        result
    }

    pub async fn rotate_remote_pin(&self) -> CoreResult<()> {
        let slot = self.zones.remote_server.lock().await;
        let server = slot.as_ref().ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "远控服务未启动",
                    "Remote control service is not started",
                )
                .into(),
            )
        })?;
        server.rotate_pin()?;
        self.remote_views.lock().clear();
        Ok(())
    }

    /// Approves or denies a pending LAN Remote device pairing request.
    pub async fn decide_remote_pairing(&self, request_id: &str, allow: bool) -> bool {
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.decide_pairing(request_id, allow)
        } else {
            false
        }
    }
}

fn core_to_bridge_error(err: CoreError) -> BridgeError {
    match err {
        CoreError::Bridge(b) => b,
        CoreError::InvalidArgument(m) => BridgeError::InvalidArgument(m),
        CoreError::NotFound(m) => BridgeError::NotFound(m),
        CoreError::Conflict(m) => BridgeError::Conflict(m),
        other => BridgeError::Protocol(other.to_string()),
    }
}
