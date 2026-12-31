use super::*;

impl TwilightRuntime {
    /// Synchronously constructs a [`TwilightRuntime`] hub, wiring [`AppCore`],
    /// [`NetworkSourcesManager`], [`CoreNetworkInputProvider`] (`tae::InputProvider`),
    /// [`RadioService`], [`PodcastService`], [`PluginManager`], [`PureRustNcmGateway`],
    /// and [`ZoneRuntimeManager`].
    pub fn new(config: TwilightRuntimeConfig) -> CoreResult<Arc<Self>> {
        let app = AppCore::bootstrap(
            config.paths.clone(),
            config.native_engine.clone(),
            config.legacy_sync_on_boot,
        )?;
        let settings = app.settings().snapshot();
        cast_media::paths::initialize_cache_layout(Path::new(&settings.music_cache_path));

        let io_runtime = IoRuntimeGuard::new(
            TokioRuntimeBuilder::new_multi_thread()
                .worker_threads(2)
                .thread_name("twilight-net-io")
                .enable_all()
                .build()?,
        );

        let network_input_provider = Arc::new(CoreNetworkInputProvider::from_config(
            &config,
            Arc::clone(&io_runtime),
        ));
        if let Err(err) = app
            .playback()
            .set_input_provider(Some(network_input_provider.clone()))
        {
            warn!("failed registering CoreNetworkInputProvider on tae::Engine: {err}");
        }

        let radio = RadioService::new(config.paths.data_dir.join("radio-stations.json"));
        let radio_browser = match config.radio_mirrors {
            Some(ref mirrors) if !mirrors.is_empty() => {
                RadioBrowserClient::with_mirrors(mirrors.clone())?
            }
            _ => RadioBrowserClient::new()?,
        };
        let podcasts =
            PodcastService::new(config.paths.data_dir.join("podcast-subscriptions.json"))?;

        let proxy_cfg = config
            .proxy
            .clone()
            .unwrap_or_else(|| build_proxy_config(&settings));
        let http = ProxyAwareHttpClient::new(proxy_cfg)?;
        #[cfg(feature = "provider-fixtures")]
        let http = if config.offline_bilibili_fixture {
            http.with_offline_bili()
        } else {
            http
        };

        #[cfg(feature = "provider-fixtures")]
        let http = if let Some(dir) = config.offline_ncm_media.as_ref() {
            http.with_offline_ncm(dir)
        } else {
            http
        };
        let mut gateway_cfg = config.ncm_gateway_config.clone();
        if config.allow_loopback_http {
            gateway_cfg.allow_loopback_http = true;
        }
        let ncm_listening_sync = CoreNcmListeningSync::new();
        let ncm_song_cache = NcmSongCache::new(config.paths.cache_dir.join("ncm-cache"))
            .with_allow_loopback_http(config.allow_loopback_http);
        let ncm_gateway = PureRustNcmGateway::new(http.clone(), gateway_cfg)
            .with_song_cache(ncm_song_cache.clone());
        let ncm_cloud_transfer = CoreNcmCloudTransferService::new(ncm_gateway.clone());

        let experience_host = Arc::new(DeclarativeExperienceHost::new());
        experience_host.attach_settings(app.settings());
        let host_services = host_services::create(
            app.clone(),
            config.official_sign_in,
            experience_host.clone(),
        );

        let plugin_cfg = config.plugin_manager_config();
        let plugin_index_init = hub_plugins::build_plugin_index_service(
            &plugin_cfg.data_root,
            config.allow_loopback_http,
        );
        let plugin_manager = Arc::new(PluginManager::new(
            plugin_cfg,
            http.clone(),
            ncm_gateway.clone(),
            Some(host_services),
        ));
        let decoder_host = Arc::new(decoder::PluginDecoderHost::new(&plugin_manager, &io_runtime));
        let _ = network_input_provider.decoder_host.set(decoder_host.clone());
        app.scanner().attach_decoder_host(decoder_host);
        let qishui_auth = plugin_manager.qishui_auth().clone();

        let sync_groups_catalog_path = config
            .sync_groups_catalog_path
            .clone()
            .unwrap_or_else(|| config.paths.data_dir.join("audio-sync-groups.json"));
        let zones_store_path = config.paths.data_dir.join("zones-sessions.json");
        let zones = Arc::new(ZoneRuntimeManager::load_for(
            sync_groups_catalog_path,
            zones_store_path,
            app.db(),
            app.resolved_locale(),
        )?);
        zones.attach_settings(app.settings());

        let artwork = ArtworkBroker::new(
            plugin_manager.clone(),
            http.clone(),
            app.settings().clone(),
            config.paths.legacy_userdata_dir.as_deref(),
            &io_runtime,
        );
        let audio = Arc::new(provider_audio::Host::new(
            plugin_manager.clone(),
            config.paths.cache_dir.join("ncm-cache"),
            app.playback().provider_slots.clone(),
            io_runtime.clone(),
        ));
        audio.attach_settings(app.settings());
        audio.attach_diagnostics(config.paths.data_dir.join("audio-recovery.jsonl"));
        let _ = network_input_provider.provider_audio.set(audio);
        app.playback()
            .provider_slots
            .attached
            .store(true, Ordering::Release);
        let (podcast_shutdown, _) = tokio::sync::watch::channel(false);
        let podcast_progress = podcast_progress::Observer::start(podcasts.clone(), &io_runtime);
        let _ = app
            .playback()
            .podcast_progress
            .set(podcast_progress.clone());
        let downloads = provider_downloads::CoreDownloadsService::with_artwork(
            Arc::clone(&app),
            Arc::clone(&plugin_manager),
            http.clone(),
            Some(artwork.clone()),
        );
        let initial_sync_status = ListeningSyncLiveStatus {
            enabled: settings.ncm_listening_sync_enabled,
            available: true,
            ..Default::default()
        };

        let _ = zones.cast_playback.set(Arc::downgrade(app.playback()));
        let rt = Arc::new_cyclic(|weak| Self {
            cast_io: io_runtime.clone(),
            cast_jobs: Default::default(),
            cast_user_epoch: Default::default(),
            remote_views: Default::default(),
            web_queue_stamp: Default::default(),
            remote_artwork: Default::default(),
            remote_rpc: Default::default(),
            remote_plugins: AsyncMutex::new(remote_bridge::protocol::PluginState::new(
                config.remote_plugin_management,
                config.headless,
            )),
            remote_dsp: Default::default(),
            weak: weak.clone(),
            requested_metadata: Default::default(),
            rhine_documents: Default::default(),
            metadata_stopped: AtomicBool::new(false),
            discovery_station_task: Default::default(),
            metadata_watch: Default::default(),
            apple_identity: Default::default(),
            podcast_scheduler: Default::default(),
            podcast_progress,
            podcast_shutdown,
            scrobble_watch: Default::default(),
            scrobble_status: SyncRwLock::new(initial_sync_status),
            metadata_provider_epochs: Default::default(),
            collection_index: Arc::new(twilight_db::collection_search::CollectionIndexCache::new(
                app.db().clone(),
            )),
            config,
            app,
            network_sources: network_input_provider.network_sources.clone(),
            network_library_store: network_input_provider.library_store.clone(),
            artwork,
            network_input_provider,
            radio,
            radio_browser,
            podcasts,
            http,
            lyric_web: Default::default(),
            current_favorite: Default::default(),
            provider_browse: Default::default(),
            discovery_landing: Default::default(),
            movie_lookup: Default::default(),
            ncm_gateway,
            ncm_listening_sync,
            ncm_song_cache,
            ncm_cloud_transfer,
            qishui_auth,
            plugin_manager,
            plugin_index: plugin_index_init.service,
            plugin_index_url: plugin_index_init.index_url,
            plugin_index_trust_error: plugin_index_init.trust_store_error,
            downloads,
            experience_host,
            zones,
        });
        let _ = rt.app.playback().cast_route.owner.set(Arc::downgrade(&rt));
        Ok(rt)
    }

    /// Constructs [`TwilightRuntime`] and executes [`Self::initialize_async`]
    /// (plugin discovery + bundled NCM auto-bootstrap + initial network cache warm).
    pub async fn bootstrap(config: TwilightRuntimeConfig) -> CoreResult<Arc<Self>> {
        let rt = Self::new(config)?;
        rt.initialize_async().await?;
        rt.restore_configured_remote().await;
        Ok(rt)
    }

    /// Discovers plugins, auto-activates ALL enabled plugins (Provider, Ui, Tool, Theme, Dsp),
    /// and pre-warms cached `network-sources/library.json` entries for immediate `InputProvider` opens.
    pub async fn initialize_async(&self) -> CoreResult<PluginStartupPlan> {
        self.warm_network_entries_cache().await;
        let plan = self.plugin_manager.discover_plugins().await?;
        let descriptors = self.plugin_manager.list_descriptors().await;
        // Side by side, so one slow plugin does not keep the other sources waiting.
        let mut starting = tokio::task::JoinSet::new();
        for id in &plan.ordered_ids {
            if descriptors.iter().any(|d| {
                d.manifest.id == *id
                    && d.enabled
                    && d.manifest.main.is_some()
                    && (!d.built_in || self.config.auto_activate_bundled_providers)
                    && (!self.config.headless
                        || !d.manifest.plugin_type.iter().any(|kind| {
                            matches!(
                                kind,
                                twilight_plugins::TwilightPluginType::Ui
                                    | twilight_plugins::TwilightPluginType::Theme
                                    | twilight_plugins::TwilightPluginType::Dsp
                            )
                        }))
            }) {
                let (manager, id) = (self.plugin_manager.clone(), id.clone());
                starting.spawn(async move {
                    if let Err(err) = manager.ensure_plugin_active(&id).await {
                        warn!("unable to start enabled plugin {id}: {err}");
                    }
                });
            }
        }
        while starting.join_next().await.is_some() {}
        self.restore_discovery_station()?;
        self.watch_metadata_configuration();
        self.refresh_apple_identities();
        {
            let mut sched = self.podcast_scheduler.lock();
            if sched.is_none() {
                let _ = self.podcast_shutdown.send(false);
                *sched = Some(twilight_network::spawn_refresh_scheduler(
                    self.podcasts.clone(),
                    None,
                    self.podcast_shutdown.subscribe(),
                ));
            }
        }
        self.watch_ncm_listening_sync();
        let p = self.app.settings().snapshot().music_identification;
        if (twilight_db::metadata_work::library_work_pending(self.app.db())?
            || (p.new_imports || p.history) && p.setup.as_deref() != Some("pending"))
            && let Err(err) = self.metadata_owner().await
        {
            warn!("requested metadata recovery postponed: {err}");
        }
        Ok(plan)
    }

    /// Proxy-aware HTTP(S) + WebSocket client.
    pub async fn refresh_proxy_preferences(&self) {
        self.http
            .update_config(build_proxy_config(&self.app.settings().snapshot()))
            .await;
    }
}

impl TwilightRuntimeConfig {
    fn plugin_manager_config(&self) -> PluginManagerConfig {
        let data_root = self
            .plugin_data_root
            .clone()
            .unwrap_or_else(|| self.paths.data_dir.join("plugin-data"));
        PluginManagerConfig {
            plugins_dir: self
                .plugins_dir
                .clone()
                .unwrap_or_else(|| self.paths.data_dir.join("plugins")),
            bundled_plugins_dir: self
                .bundled_plugins_dir
                .clone()
                .or_else(resolve_default_bundled_plugins_dir),
            state_file: data_root.join("plugin-states.json"),
            data_root,
            host_version: hub_plugins::PLUGIN_HOST_COMPAT_VERSION.to_string(),
            allow_loopback_http: self.allow_loopback_http,
            idle_hibernate_ms: self.plugin_idle_hibernate_ms,
            official_ncm_login_available: self.official_ncm_login_available
                && self.official_sign_in.is_some(),
        }
    }
}

fn resolve_default_bundled_plugins_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources").join("plugins"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins"));
    candidates.push(PathBuf::from("resources/plugins"));
    candidates.into_iter().find(|p| p.is_dir())
}

fn build_proxy_config(settings: &AppSettings) -> PluginProxyConfig {
    let custom_url = {
        let host = settings.proxy_host.trim();
        if !host.is_empty() && settings.proxy_port > 0 {
            if host.contains("://") {
                Some(format!("{host}:{}", settings.proxy_port))
            } else {
                Some(format!("http://{host}:{}", settings.proxy_port))
            }
        } else {
            None
        }
    };
    PluginProxyConfig {
        mode: match settings.proxy_mode {
            ProxyMode::Auto => PluginProxyMode::Auto,
            ProxyMode::Custom => PluginProxyMode::Custom,
            ProxyMode::Off => PluginProxyMode::Off,
        },
        custom_url,
        ..Default::default()
    }
}
