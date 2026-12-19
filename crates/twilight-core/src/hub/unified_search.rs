use super::*;

/// Podcast search result associating an episode with its parent subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedPodcastSearchHit {
    pub subscription_id: String,
    pub subscription_title: String,
    pub episode: PodcastEpisode,
}

/// Streaming provider search result returned from a plugin media provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedProviderSearchHit {
    pub plugin_id: String,
    pub provider_id: String,
    pub items: Vec<Value>,
    pub total: usize,
}

/// Options controlling [`TwilightRuntime::search_unified`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedSearchOptions {
    pub query: String,
    pub local_limit: usize,
    pub network_limit: usize,
    pub radio_limit: usize,
    pub podcast_limit: usize,
    pub provider_limit: usize,
    pub include_radio_browser: bool,
    pub provider_ids: Option<Vec<String>>,
}

impl Default for UnifiedSearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            local_limit: 50,
            network_limit: 50,
            radio_limit: 25,
            podcast_limit: 25,
            provider_limit: 30,
            include_radio_browser: false,
            provider_ids: None,
        }
    }
}

/// Combined search output across local SQLite, network sources, radio, podcasts, and plugins.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedSearchResults {
    pub query: String,
    pub local_tracks: Vec<TrackRecord>,
    pub network_entries: Vec<NetworkEntry>,
    pub saved_radio_stations: Vec<RadioStation>,
    pub remote_radio_stations: Vec<RadioBrowserStation>,
    pub podcast_episodes: Vec<UnifiedPodcastSearchHit>,
    pub provider_hits: Vec<UnifiedProviderSearchHit>,
}

impl TwilightRuntime {
    /// Searches across local SQLite tracks, indexed network source entries, saved & remote radio,
    /// subscribed podcast episodes, and active plugin media providers concurrently/cleanly.
    pub async fn search_unified(
        &self,
        opts: &UnifiedSearchOptions,
    ) -> CoreResult<UnifiedSearchResults> {
        let q_trim = opts.query.trim().to_string();
        if q_trim.is_empty() {
            return Ok(UnifiedSearchResults {
                query: String::new(),
                ..Default::default()
            });
        }
        let q_lower = q_trim.to_lowercase();

        // 1. Local SQLite FTS5 / covering snapshot search (offloaded via spawn_blocking if needed).
        let db = self.app.db().clone();
        let q_local = q_trim.clone();
        let local_limit = opts.local_limit.clamp(1, 500);
        let local_tracks = tokio::task::spawn_blocking(move || -> CoreResult<Vec<TrackRecord>> {
            let lq = LibraryQuery {
                search: Some(q_local),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(&db, &lq)?;
            let page = LibraryPagedReader::default().hydrate_window(&db, &snap, 0, local_limit)?;
            Ok(page.items)
        })
        .await
        .map_err(|e| CoreError::Conflict(format!("local search task join failed: {e}")))??;

        // 2. Indexed Network Sources search + warm lookup cache.
        let network_entries = self
            .network_sources
            .search_library(None, &q_trim, opts.network_limit.max(1))
            .await?;
        self.cache_network_entries(&network_entries);

        // 3. Saved Radio Stations + optional remote RadioBrowser mirrors.
        let saved_stations = self.radio.list_stations().await?;
        let saved_radio_stations: Vec<RadioStation> = saved_stations
            .into_iter()
            .filter(|st| {
                st.name.to_lowercase().contains(&q_lower)
                    || st
                        .country
                        .as_deref()
                        .is_some_and(|c| c.to_lowercase().contains(&q_lower))
                    || st.tags.iter().any(|t| t.to_lowercase().contains(&q_lower))
            })
            .take(opts.radio_limit.max(1))
            .collect();

        let remote_radio_stations = if opts.include_radio_browser {
            self.radio_browser
                .search(&q_trim, opts.radio_limit.clamp(1, 50), 0)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // 4. Podcast Subscriptions episode filter.
        let subscriptions = self.podcasts.list_subscriptions().await?;
        let mut podcast_episodes = Vec::new();
        for sub in subscriptions {
            for ep in sub.episodes {
                if podcast_episodes.len() >= opts.podcast_limit.max(1) {
                    break;
                }
                let matches = ep.title.to_lowercase().contains(&q_lower)
                    || sub.title.to_lowercase().contains(&q_lower)
                    || ep
                        .description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&q_lower));
                if matches {
                    podcast_episodes.push(UnifiedPodcastSearchHit {
                        subscription_id: sub.id.clone(),
                        subscription_title: sub.title.clone(),
                        episode: ep,
                    });
                }
            }
            if podcast_episodes.len() >= opts.podcast_limit.max(1) {
                break;
            }
        }

        // 5. Enabled Plugin Media Providers supporting Search.
        let mut provider_hits = Vec::new();
        let providers = self.plugin_manager.list_registered_providers().await;
        for reg in providers {
            if let Some(ref filter_ids) = opts.provider_ids
                && !filter_ids
                    .iter()
                    .any(|id| id == &reg.id || id == &reg.plugin_id)
            {
                continue;
            }
            if !reg
                .capabilities
                .contains(&TwilightMediaProviderCapability::Search)
                && !reg
                    .supported_methods
                    .iter()
                    .any(|m| m == "searchSongs" || m == "search")
            {
                continue;
            }
            let method = if reg.supported_methods.iter().any(|m| m == "searchSongs") {
                "searchSongs"
            } else {
                "search"
            };
            match self
                .plugin_manager
                .invoke_provider(
                    &reg.plugin_id,
                    &reg.id,
                    method,
                    &[
                        json!(q_trim),
                        json!(opts.provider_limit.clamp(1, 100)),
                        json!(0),
                    ],
                    None,
                )
                .await
            {
                Ok(val) => {
                    let items = val
                        .get("items")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| val.as_array().cloned())
                        .unwrap_or_default();
                    let total = val
                        .get("total")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize)
                        .unwrap_or(items.len());
                    provider_hits.push(UnifiedProviderSearchHit {
                        plugin_id: reg.plugin_id,
                        provider_id: reg.id,
                        items,
                        total,
                    });
                }
                Err(err) => {
                    warn!(
                        "provider search failed for `{}` ({}): {err}",
                        reg.id, reg.plugin_id
                    );
                }
            }
        }

        Ok(UnifiedSearchResults {
            query: q_trim,
            local_tracks,
            network_entries,
            saved_radio_stations,
            remote_radio_stations,
            podcast_episodes,
            provider_hits,
        })
    }
}
