use super::*;

impl TwilightRuntime {
    /// Configures or clears the native QQ Music official WebView2 sign-in handler exposed to
    /// `twilight.qqmusicAuth.officialLogin`.
    pub fn set_qqmusic_official_sign_in(&self, handler: Option<OfficialSignIn>) {
        let wrapped = handler.map(
            |f| -> twilight_plugins::runtime::qishui::QqMusicOfficialSignIn {
                Arc::new(move |cancel| f(cancel))
            },
        );
        self.plugin_manager.set_qqmusic_official_sign_in(wrapped);
    }

    /// Resolve media for a real queue occurrence. Keep public search outside the UI
    /// thread and only instantiate the portable movie service when a surface needs it.
    pub async fn playing_movie(
        &self,
        entry: twilight_db::queue::QueueEntryView,
        quality: &str,
        source: &str,
        force: bool,
    ) -> std::result::Result<Option<twilight_plugins::mv_media::ProviderMovie>, String> {
        let app = self.app.clone();
        let dto =
            tokio::task::spawn_blocking(move || playing_sources::occurrence_dto(&app, &entry))
                .await
                .map_err(|e| e.to_string())??;
        if matches!(dto["source"].as_str(), Some("radio" | "podcast")) {
            return Ok(None);
        }
        let locale = self.app.resolved_locale();
        let service = {
            let mut slot = self.movie_lookup.lock().await;
            if self.metadata_stopped.load(Ordering::Acquire) {
                return Err(
                    crate::i18n::pick(locale, "播放器正在关闭", "Player is shutting down").into(),
                );
            }
            if slot.is_none() {
                *slot = Some(Arc::new(
                    twilight_plugins::movie_lookup::MovieLookup::start(
                        self.plugin_manager.clone(),
                        self.http.clone(),
                    )
                    .await
                    .map_err(|e| e.to_string())?,
                ))
            }
            slot.as_ref().unwrap().clone()
        };
        service
            .resolve(dto, quality, source, force)
            .await
            .map_err(|e| e.to_string())
    }

    /// Read-only NetEase toplists accessor for Home / Discovery consumers (`F3 OnlineHome`).
    pub async fn ncm_toplists(
        &self,
        force: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<Vec<Value>> {
        let ctx = self
            .discovery_context(DiscoveryKind::Home, Some("ncm".into()), cancel.clone())
            .await?;
        self.discovery_charts(&ctx, force, &cancel).await
    }

    /// Lists all discovered plugins and their runtime status descriptors.
    pub async fn list_plugins(&self) -> Vec<TwilightPluginDescriptor> {
        self.plugin_manager.list_descriptors().await
    }

    /// Persists enable/disable state for `plugin_id` in `plugin-states.json`,
    /// starts or stops its sandboxed runtime (for ALL plugin types), and refreshes discovery.
    pub async fn set_plugin_enabled(&self, plugin_id: &str, enabled: bool) -> CoreResult<()> {
        self.set_plugin_enabled_and_sync(plugin_id, enabled)
            .await
            .map(|_| ())
    }

    /// Lists all registered `mediaProvider` instances from activated plugins.
    pub async fn list_providers(&self) -> Vec<TwilightMediaProviderRegistration> {
        self.plugin_manager.list_registered_providers().await
    }

    /// Starts NetEase Cloud Music QR login via the active `ncm-provider` plugin
    /// (falling back to direct [`PureRustNcmGateway`] `/login/qr/key` + `/login/qr/create` if inactive).
    pub async fn ncm_start_qr_login(&self) -> CoreResult<Value> {
        if let Ok(()) = self
            .plugin_manager
            .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
            .await
            && let Ok(res) = self
                .plugin_manager
                .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "getQrLogin", &[], None)
                .await
        {
            return Ok(res);
        }

        let key_resp = self.ncm_gateway.invoke("/login/qr/key", &json!({})).await?;
        let unikey = key_resp
            .body
            .get("unikey")
            .or_else(|| key_resp.body.pointer("/data/unikey"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if unikey.is_empty() {
            return Err(CoreError::Plugin(PluginError::Network(
                "NCM gateway did not return QR unikey".into(),
            )));
        }
        let img_resp = self
            .ncm_gateway
            .invoke("/login/qr/create", &json!({ "key": unikey, "qrimg": true }))
            .await?;
        Ok(json!({
            "key": unikey,
            "qrurl": img_resp.body.pointer("/data/qrurl").cloned().unwrap_or(Value::Null),
            "imageDataUrl": img_resp.body.pointer("/data/qrimg").cloned().unwrap_or(Value::Null),
        }))
    }

    /// Polls NetEase Cloud Music QR login status (`800` expired / `801` waiting / `802` scanned / `803` success).
    pub async fn ncm_check_qr_login(&self, key: &str) -> CoreResult<NcmGatewayResponse> {
        if let Ok(()) = self
            .plugin_manager
            .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
            .await
            && let Ok(body) = self
                .plugin_manager
                .invoke_provider(
                    INTERNAL_NCM_PLUGIN_ID,
                    "ncm",
                    "checkQrLogin",
                    &[json!(key)],
                    None,
                )
                .await
        {
            return Ok(NcmGatewayResponse {
                status: 200,
                body,
                cookie: Vec::new(),
            });
        }

        Ok(self
            .ncm_gateway
            .invoke("/login/qr/check", &json!({ "key": key }))
            .await?)
    }

    /// Resolves a playable URL from a plugin `mediaProvider` (`getPlaybackUrl`), updating the
    /// plugin idle hibernation playback guard cleanly.
    pub async fn resolve_provider_playback_url(
        &self,
        plugin_id: &str,
        provider_id: &str,
        track_dto: &Value,
        quality: Option<NcmPlaybackQuality>,
    ) -> CoreResult<Value> {
        let tier = quality.unwrap_or_else(|| self.app.settings().snapshot().ncm_playback_quality);
        let q_str = ncm_quality_str(tier);
        let res = self
            .plugin_manager
            .invoke_provider(
                plugin_id,
                provider_id,
                "getPlaybackUrl",
                &[
                    track_dto.clone(),
                    json!({ "quality": q_str, "_twilightSourceIdentity": true }),
                ],
                None,
            )
            .await?;
        let active_url = res
            .get("streamUrl")
            .or_else(|| res.get("url"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        self.plugin_manager
            .set_active_playback_url(active_url)
            .await;
        Ok(res)
    }

    /// Resolves multi-layer lyrics adhering strictly to Twilight Echo's cascade:
    /// `[0] manual > [1] local sidecar/embedded & AMLL > [2] provider/online fallback`.
    ///
    /// When `force_provider_lookup` is `false`, provider lookup (`getLyrics`) is only invoked if
    /// `[0]` manual and `[1]` local/AMLL sources produced no original lyrics yet.
    pub async fn resolve_track_lyrics_with_providers(
        &self,
        req: TrackLyricsRequest,
        provider_hint: Option<(&str, &str, Value)>,
        force_provider_lookup: bool,
    ) -> ResolvedTrackLyricsSession {
        let mut prepared = self.app.lyrics().prepare_track_lyrics(&req, None);
        let local = twilight_media::lyrics::resolve_lyrics_with_sources(prepared.input.clone());
        if !prepared.manual_only()
            && (force_provider_lookup || local.lyrics.is_none())
            && req.provider_lyrics.is_none()
            && let Some((plugin, provider, track)) = provider_hint
        {
            match self
                .plugin_manager
                .invoke_provider(plugin, provider, "getLyrics", &[track], None)
                .await
            {
                Ok(v) => {
                    prepared.input.provider_lyrics = non_empty_str(&v["lyrics"]);
                    prepared.input.provider_word_lyrics = non_empty_str(&v["wordLyrics"]);
                    prepared.input.provider_translation = non_empty_str(&v["translatedLyrics"]);
                }
                Err(err) => {
                    prepared.input.provider_failed = true;
                    warn!("provider lyrics fallback failed for {plugin}/{provider}: {err}");
                }
            }
        }
        prepared.finish()
    }

    /// Launches/reuses the unified [`SandboxedPluginInstance`] owned by `plugin_manager`
    /// and invokes its `onExperienceAction` callback.
    pub async fn dispatch_experience_action(
        &self,
        plugin_id: &str,
        event: &ExperienceActionEvent,
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .dispatch_experience_action(plugin_id, event)
            .await?)
    }

    /// Invokes a command registered by `plugin_id` (`commands.register` / `ui.onCommand`)
    /// on the unified `plugin_manager` runtime instance.
    pub async fn invoke_plugin_command(
        &self,
        plugin_id: &str,
        command_id: &str,
        args: &[Value],
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .invoke_command(plugin_id, command_id, args)
            .await?)
    }

    /// Invokes `twilight.experience.onRequest` handlers on the unified `plugin_manager` runtime instance.
    pub async fn invoke_experience_request(
        &self,
        plugin_id: &str,
        request: &Value,
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .invoke_experience_request(plugin_id, request)
            .await?)
    }
}

fn non_empty_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}
