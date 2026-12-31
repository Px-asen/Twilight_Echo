use super::*;
use crate::mv_media::RecordingCache;

struct ActiveCall<'a>(&'a std::sync::Mutex<PluginHostIdleTracker>, &'a str);
impl Drop for ActiveCall<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap()
            .end_rpc(self.1, chrono::Utc::now().timestamp_millis().max(0) as u64);
    }
}

fn provider_timeout_for_method(
    method: &str,
    default_rpc: Duration,
    override_opt: Option<Duration>,
) -> Duration {
    if let Some(d) = override_opt {
        return d;
    }
    match method {
        "openOfficialLogin" => default_rpc.max(Duration::from_secs(240)),
        "fetchPlaylistTracks"
        | "fetchPlaylistTracksPage"
        | "fetchUserLibrary"
        | "fetchLikedTracks"
        | "fetchLikedTracksPage"
        | "fetchCloudSongsPage" => default_rpc.max(Duration::from_secs(120)),
        "reportListening" => default_rpc.max(Duration::from_secs(45)),
        _ => default_rpc,
    }
}

impl PluginManager {
    /// Invokes any mediaProvider method cleanly, transparently waking the plugin if hibernated.
    /// Releases `active_runtimes` mutex before awaiting execution so concurrent slots and plugins proceed freely.
    pub async fn invoke_provider(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        idempotency_key: Option<&str>,
    ) -> Result<Value> {
        self.invoke_provider_with_options(
            plugin_id,
            provider_id,
            method,
            args,
            ProviderCallOptions {
                idempotency_key: idempotency_key.map(ToString::to_string),
                ..Default::default()
            },
        )
        .await
    }

    async fn account_call_gate(&self, plugin: &str, provider: &str) -> Arc<RwLock<()>> {
        self.inner
            .account_calls
            .lock()
            .await
            .entry((plugin.into(), provider.into()))
            .or_insert_with(|| Arc::new(RwLock::new(())))
            .clone()
    }

    /// Keep the captured account stable while this call waits for an RPC slot and executes.
    /// Account changes take the exclusive side of the same gate before entering the plugin.
    pub async fn invoke_account_provider(
        &self,
        plugin: &str,
        provider: &str,
        generation: u64,
        method: &str,
        args: &[Value],
    ) -> Result<Value> {
        let gate = self.account_call_gate(plugin, provider).await;
        let _account = gate.read().await;
        if self.account_generation(plugin, provider).await != Some(generation) {
            return Err(PluginError::InvalidInput(
                "音源或账号已变化，请重新打开歌单".into(),
            ));
        }
        self.provider_call_with_options(
            plugin,
            provider,
            method,
            args,
            None,
            ProviderCall::Regular,
            RpcPriority::Normal,
            None,
        )
        .await
    }

    /// This operation is called only by the desktop account form. An ordinary
    /// plugin invocation or a value written by a plugin cannot authorize a server.
    pub async fn login_with_server_account(
        &self,
        plugin: &str,
        provider: &str,
        args: &[Value],
    ) -> Result<Value> {
        let Some(kind) = crate::runtime::selfhost::Server::pair(plugin, provider) else {
            return self
                .invoke_provider(plugin, provider, "loginWithServer", args, None)
                .await;
        };
        self.ensure_plugin_active(plugin).await?;
        let gate = self.account_call_gate(plugin, provider).await;
        let _account = gate.write().await;
        let binding = self
            .inner
            .active_runtimes
            .lock()
            .await
            .get(plugin)
            .and_then(|r| r.selfhost.clone())
            .filter(|b| b.kind == kind);
        let Some(binding) = binding else {
            return self
                .invoke_provider_after_account_gate(
                    plugin,
                    provider,
                    "loginWithServer",
                    args,
                    Default::default(),
                )
                .await;
        };
        let attempt = binding.begin(
            args.first()
                .and_then(Value::as_str)
                .ok_or_else(|| PluginError::InvalidInput("缺少服务器地址".into()))?,
        )?;
        let val = self
            .invoke_provider_after_account_gate(
                plugin,
                provider,
                "loginWithServer",
                args,
                Default::default(),
            )
            .await?;
        if val["loggedIn"] == true {
            attempt.commit()?;
        }
        Ok(val)
    }
    /// Invokes a mediaProvider method with explicit priority, timeout override, and cancellation options.
    pub async fn invoke_provider_with_options(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        options: ProviderCallOptions,
    ) -> Result<Value> {
        let gate = self.account_call_gate(plugin_id, provider_id).await;
        let account_change = method == "logout"
            || method.starts_with("login")
            || matches!(method, "openOfficialLogin" | "checkQrLogin");
        let _account = if account_change {
            Some(gate.write().await)
        } else {
            None
        };
        if method == "logout"
            && let Some(k) = crate::runtime::selfhost::Server::pair(plugin_id, provider_id)
        {
            self.inner.selfhost.bind(k).revoke()?;
        }
        self.invoke_provider_after_account_gate(plugin_id, provider_id, method, args, options)
            .await
    }
    async fn invoke_provider_after_account_gate(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        options: ProviderCallOptions,
    ) -> Result<Value> {
        let value = self
            .provider_call_with_options(
                plugin_id,
                provider_id,
                method,
                args,
                options.idempotency_key.as_deref(),
                if options.metadata_signal {
                    ProviderCall::Cancellable
                } else {
                    ProviderCall::Regular
                },
                options.priority,
                options.timeout_override,
            )
            .await?;
        let signed_in_by_qr = if method == "checkQrLogin" {
            let expected = self
                .inner
                .provider_index
                .read()
                .await
                .get(provider_id)
                .and_then(|p| p.ui.as_ref()?.qr_status_codes.as_ref())
                .map_or(803, |c| c.success);
            value["code"].as_i64() == Some(expected)
        } else {
            false
        };
        if method == "logout"
            || method.starts_with("login")
            || method == "openOfficialLogin"
            || signed_in_by_qr
        {
            if let Some(stamp) = self
                .inner
                .provider_generations
                .write()
                .await
                .get_mut(provider_id)
            {
                *stamp = self.inner.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1;
            }
        }
        Ok(value)
    }

    /// Resolve one logical recording just before playback. Local audio is only
    /// accepted from the bundled NetEase cache service and validated by its host.
    pub async fn resolve_recording(
        &self,
        plugin: &str,
        provider: &str,
        track: &Value,
        quality: &str,
        force: bool,
    ) -> Result<crate::mv_media::RecordingSource> {
        self.resolve_recording_with_cache(plugin, provider, track, quality, force, RecordingCache::Provider).await
    }

    pub async fn resolve_recording_with_cache(
        &self,
        plugin: &str,
        provider: &str,
        track: &Value,
        quality: &str,
        force: bool,
        cache: RecordingCache,
    ) -> Result<crate::mv_media::RecordingSource> {
        let registration = self
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .find(|p| {
                p.plugin_id == plugin
                    && p.id == provider
                    && p.supported_methods.iter().any(|m| m == "getPlaybackUrl")
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
            .ok_or_else(|| PluginError::NotFound("音源未安装、未启用或不可用".into()))?;
        let mut options = serde_json::json!({"quality":quality,"force":force,"_twilightSourceIdentity":true});
        if plugin == crate::types::INTERNAL_NCM_PLUGIN_ID {
            match cache {
                RecordingCache::PrepareAutoMix => options["_twilightAutoMixPrepare"] = true.into(),
                RecordingCache::Off => options["_twilightNoCache"] = true.into(),
                RecordingCache::Provider => {}
            }
        }
        let raw = self
            .invoke_provider(
                &registration.plugin_id,
                &registration.id,
                "getPlaybackUrl",
                &[track.clone(), options],
                None,
            )
            .await?;
        let src = raw["streamUrl"]
            .as_str()
            .or_else(|| raw["url"].as_str())
            .or_else(|| raw.as_str())
            .ok_or_else(|| PluginError::InvalidInput("音源未返回播放地址".into()))?;
        let expiry = raw["providerSource"]["expiresAt"]
            .as_i64()
            .or_else(|| raw["expiresAt"].as_i64());
        if let Some(k) = crate::runtime::selfhost::Server::pair(plugin, provider) {
            if let Some(binding) = self
                .inner
                .active_runtimes
                .lock()
                .await
                .get(plugin)
                .and_then(|r| r.selfhost.clone())
                .filter(|b| b.kind == k)
            {
                let (url, permit) = binding.resolve_ticket(src)?;
                return Ok(crate::mv_media::RecordingSource::Remote {
                    media: crate::mv_media::GrantedMedia::selfhost(&self.inner.http, url, permit),
                    expires_at: expiry,
                });
            }
        }
        if crate::runtime::official_bili::is_ticket(src) {
            let media = self
                .inner
                .official_tickets
                .lock()
                .unwrap()
                .get(plugin)
                .and_then(|t| t.resolve(src))
                .ok_or_else(|| PluginError::Security("本次音源会话的媒体授权已失效".into()))?;
            return Ok(crate::mv_media::RecordingSource::Remote {
                media,
                expires_at: expiry,
            });
        }
        if let Some(media) =
            crate::mv_media::GrantedMedia::song(&self.inner.http, src, raw["referer"].as_str())
        {
            return Ok(crate::mv_media::RecordingSource::Remote {
                media,
                expires_at: expiry,
            });
        }
        if plugin == crate::types::INTERNAL_NCM_PLUGIN_ID && std::path::Path::new(src).is_absolute()
        {
            return Ok(crate::mv_media::RecordingSource::ManagedCache(
                std::path::PathBuf::from(src),
            ));
        }
        Err(PluginError::Security("音源返回的播放地址未获授权".into()))
    }

    pub(crate) async fn search_movie_songs(
        &self,
        plugin: &str,
        provider: &str,
        args: &[Value],
    ) -> Result<Value> {
        self.provider_call_with_options(
            plugin,
            provider,
            "searchSongs",
            args,
            None,
            ProviderCall::MovieSearch,
            RpcPriority::Normal,
            None,
        )
        .await
    }

    /// Resolve a movie through an enabled provider and return host-owned media capabilities.
    /// The provider URL and optional CDN Referer never enter a core snapshot or renderer DTO.
    pub async fn resolve_provider_movie(
        &self,
        plugin_id: &str,
        provider_id: &str,
        track: &Value,
        quality: &str,
        force: bool,
    ) -> Result<Option<crate::mv_media::ProviderMovie>> {
        let raw = self
            .invoke_provider(
                plugin_id,
                provider_id,
                "getTrackMv",
                &[
                    track.clone(),
                    serde_json::json!({"quality":quality,"force":force}),
                ],
                None,
            )
            .await?;
        Ok(crate::mv_media::protect(
            &raw,
            provider_id,
            &self.inner.http,
        ))
    }

    /// An extra login action is declared by the active provider. Dropping the future
    /// cancels this invocation via its API v4 request context, not the entire plugin.
    pub async fn invoke_login_action(
        &self,
        plugin: &str,
        provider: &str,
        method: &str,
    ) -> Result<Value> {
        let allowed = self
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .any(|p| {
                p.plugin_id == plugin
                    && p.id == provider
                    && p.supported_methods.iter().any(|m| m == method)
                    && p.ui
                        .as_ref()
                        .and_then(|ui| ui.login_extra_actions.as_ref())
                        .is_some_and(|a| a.iter().any(|a| a.method == method))
            });
        if !allowed {
            return Err(PluginError::InvalidInput("当前平台未提供此登录方式".into()));
        }
        let gate = self.account_call_gate(plugin, provider).await;
        let _account = gate.write().await;
        let value = self
            .provider_call_with_options(
                plugin,
                provider,
                method,
                &[],
                None,
                ProviderCall::Cancellable,
                RpcPriority::High,
                None,
            )
            .await?;
        if value["loggedIn"] != false
            && let Some(stamp) = self
                .inner
                .provider_generations
                .write()
                .await
                .get_mut(provider)
        {
            *stamp = self.inner.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        }
        Ok(value)
    }

    /// Run a personal-cloud RPC with the invocation signal so cancelling an upload
    /// also cancels its pending upstream authorization/import, not just the desktop future.
    pub async fn cloud_transfer_call(
        &self,
        method: &str,
        args: &[Value],
        key: Option<&str>,
    ) -> Result<Value> {
        if !matches!(
            method,
            "prepareCloudUpload" | "completeCloudUpload" | "getCloudDownloadUrl"
        ) {
            return Err(PluginError::InvalidInput("无效云盘操作".into()));
        }
        self.provider_call_with_options(
            crate::INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            method,
            args,
            key,
            ProviderCall::Cancellable,
            RpcPriority::Normal,
            None,
        )
        .await
    }

    pub async fn playlist_import_queued(&self, plugin: &str) -> bool {
        self.inner.coordinators.read().await.get(plugin).is_some_and(|c| c.import_queued())
    }

    /// First-party identification/enrichment calls also receive the API v4 invocation signal.
    pub async fn invoke_metadata_provider(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
    ) -> Result<Value> {
        self.provider_call_with_options(
            plugin_id,
            provider_id,
            method,
            args,
            None,
            ProviderCall::Metadata,
            if method == "readPlaylistImportPage" { RpcPriority::High } else { RpcPriority::Low },
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn provider_call_with_options(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        key: Option<&str>,
        invocation: ProviderCall,
        priority: RpcPriority,
        timeout_override: Option<Duration>,
    ) -> Result<Value> {
        self.inner.idle_tracker.lock().unwrap().begin_rpc(
            plugin_id,
            chrono::Utc::now().timestamp_millis().max(0) as u64,
        );
        let _call = ActiveCall(&self.inner.idle_tracker, plugin_id);
        let rt = self.get_active_runtime(plugin_id).await?;
        let timeout = provider_timeout_for_method(
            method,
            Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
            timeout_override,
        );
        let scope = rt.selfhost.as_ref().map(|b| b.generation()).transpose()?;
        if method == "getPlaybackUrl"
            && let (Some(b), Some(t)) = (&rt.selfhost, args.first())
        {
            b.check_record_origin(t)?;
        }
        // Only coalesce read-only metadata. The read gate spans queueing and execution,
        // so an account change cannot share or observe an earlier account's response.
        let call = if matches!(invocation, ProviderCall::Metadata)
            && matches!(method, "readPlaylistImportPage" | "searchSongs" | "searchRecordingIdentities"
                | "fetchAlbumMetadata" | "fetchTrackMetadata" | "fetchArtistMetadata")
        {
            let gate = self.account_call_gate(plugin_id, provider_id).await;
            let _account = gate.read().await;
            let coordinator = rt.rpc_coordinator();
            let read_key = serde_json::to_string(&(
                coordinator.current_epoch(), rt.generation, provider_id, method, args
            ))?;
            let runtime = rt.clone();
            let (provider, name, input) = (provider_id.to_owned(), method.to_owned(), args.to_vec());
            coordinator.share_read(read_key, async move {
                runtime.provider_call(&provider, &name, &input, None, invocation, priority, timeout).await
            }).await
        } else {
            rt.provider_call(provider_id, method, args, key, invocation, priority, timeout).await
        };
        #[cfg(feature = "provider-fixtures")]
        if plugin_id == "com.twilightecho.provider.qqmusic" && call.is_err() {
            self.inner.http.qq_fixture_record(method);
        }
        let mut result = call?;
        if let (Some(g), Some(b)) = (scope, &rt.selfhost)
            && b.generation()? != g
        {
            return Err(PluginError::Security("自建服务器授权已变化".into()));
        }
        if method == "getPlaybackUrl"
            && let Some(binding) = &rt.selfhost
        {
            let src = result
                .as_str()
                .or_else(|| result["streamUrl"].as_str())
                .or_else(|| result["url"].as_str())
                .ok_or_else(|| PluginError::InvalidInput("音源未返回播放地址".into()))?;
            let ticket = binding.ticket(src)?;
            if Some(binding.generation()?) != scope {
                return Err(PluginError::Security("自建服务器授权已变化".into()));
            }
            return Ok(Value::String(ticket));
        }
        if let Some(binding) = &rt.selfhost {
            binding.protect_covers(&mut result);
            if Some(binding.generation()?) != scope {
                return Err(PluginError::Security("自建服务器授权已变化".into()));
            }
        }
        Ok(result)
    }

    /// Test-only mobile responses; this handle is absent from production builds and plugin APIs.
    #[cfg(feature = "provider-fixtures")]
    pub fn fixture_qishui_phone(&self, action: &str) -> Result<()> {
        self.inner.http.fixture_qishui_phone(action)
    }
    #[cfg(feature = "provider-fixtures")]
    pub fn fixture_qq_phone(&self, action: &str) -> Result<()> {
        self.inner.http.fixture_qq_phone(action)
    }
    #[cfg(feature = "provider-fixtures")]
    pub fn fixture_qq_calls(&self) -> Vec<String> {
        self.inner.http.qq_fixture_calls()
    }
    pub fn selfhost_image_active(&self, id: &str) -> bool {
        self.inner.selfhost.image_active(id)
    }
    pub async fn fetch_selfhost_image(
        &self,
        id: &str,
    ) -> Result<crate::mv_media::cover::ImageResponse> {
        self.inner.selfhost.fetch_image(id, &self.inner.http).await
    }
}
