use super::*;

/// Page actions mirror the source's distinct track snapshots and queue behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkPageTransport {
    PlayEntry,
    EnqueueEntry,
    PlayDirectory,
}

impl TwilightRuntime {
    /// Registers/updates entries in the fast lookup cache backing `twilight-network://` opens.
    pub fn cache_network_entries(&self, entries: &[NetworkEntry]) {
        let mut cache = self.network_input_provider.entries_cache.write();
        for entry in entries {
            cache.insert(
                network_entry_cache_key(&entry.profile_id, &entry.id),
                entry.clone(),
            );
        }
    }

    pub(super) async fn warm_network_entries_cache(&self) {
        if let Ok(all) = self.network_library_store.load_all().await {
            let mut cache = self.network_input_provider.entries_cache.write();
            for (pid, lib) in all {
                for entry in lib.entries {
                    cache.insert(network_entry_cache_key(&pid, &entry.id), entry);
                }
            }
        }
    }

    /// Scans a remote network directory, persists entries into `library.json`, and updates lookup cache.
    pub async fn scan_network_directory(
        &self,
        profile_id: &str,
        remote_path: Option<&str>,
    ) -> CoreResult<twilight_network::NetworkScanReport> {
        let report = self
            .network_sources
            .scan_directory(profile_id, remote_path, None)
            .await?;
        self.warm_network_entries_cache().await;
        Ok(report)
    }

    /// Directory playback captures the real, ordered browse result without starting a new
    /// transport session for each audio file. Each queue snapshot keeps its full source.
    pub fn play_network_directory(
        &self,
        entries: &[NetworkEntry],
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.queue_network_selection(entries, None, NetworkPageTransport::PlayDirectory)
    }

    /// Network page controls: Play replaces the queue; Enqueue appends without changing transport.
    pub fn queue_network_selection(
        &self,
        entries: &[NetworkEntry],
        profile_name: Option<&str>,
        intent: NetworkPageTransport,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        if entries.is_empty()
            || entries
                .iter()
                .any(|e| e.kind != twilight_network::NetworkEntryKind::Audio)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "目录没有可播放的歌曲",
                "Folder has no playable tracks",
            )));
        }
        if self.app.playback().native().is_none() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable").into(),
            ));
        }
        self.cache_network_entries(entries);
        let items = entries
            .iter()
            .map(|entry| {
                Self::named_network_queue_item(
                    entry,
                    build_network_entry_uri(&entry.profile_id, &entry.id, true),
                    profile_name,
                    profile_name.is_none() || intent == NetworkPageTransport::PlayEntry,
                )
            })
            .collect::<Vec<_>>();
        if intent == NetworkPageTransport::EnqueueEntry {
            return self.app.playback().enqueue_items(&items, false);
        }
        self.app.playback().load_tracks(
            &items,
            0,
            self.app.playback().snapshot().play_mode,
            "network",
            true,
        )
    }

    pub(super) fn network_queue_item(entry: &NetworkEntry, source: String) -> QueueInsertItem {
        Self::named_network_queue_item(entry, source, None, true)
    }
    fn named_network_queue_item(
        entry: &NetworkEntry,
        source: String,
        profile_name: Option<&str>,
        use_metadata: bool,
    ) -> QueueInsertItem {
        let meta = entry.metadata.as_ref().filter(|_| use_metadata);
        let fallback_title = if profile_name.is_some() {
            entry
                .name
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .filter(|s| !s.is_empty())
                .unwrap_or(&entry.name)
        } else {
            &entry.name
        };
        let id = format!("net:{}:{}", entry.profile_id, entry.id);
        let snap = json!({"id":id,"source":"network","streamUrl":source,"networkEntryId":entry.id,"profileId":entry.profile_id,"networkSource":{"profileId":entry.profile_id,"entry":entry},"title":meta.and_then(|m|m.title.as_deref()).unwrap_or(fallback_title),"artist":meta.and_then(|m|m.artist.as_deref()).unwrap_or(profile_name.unwrap_or("")),"album":meta.and_then(|m|m.album.as_deref()).unwrap_or(profile_name.unwrap_or("")),"duration":meta.and_then(|m|m.duration_secs).unwrap_or_default(),"protocol":entry.protocol.as_str()});
        QueueInsertItem {
            track_id: id,
            snapshot_json: Some(snap.to_string()),
        }
    }

    pub async fn clear_network_playback_cache(&self) -> CoreResult<u64> {
        let mut pinned = std::collections::HashSet::new();
        if let Some(window) = self.app.playback().snapshot().window {
            for row in window.current.iter().chain(window.next.iter()) {
                let snapshot: Option<Value> = row
                    .snapshot_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok());
                if let Some(s) = snapshot {
                    if let Some(id) = s["networkEntryId"]
                        .as_str()
                        .or_else(|| s["networkSource"]["entry"]["id"].as_str())
                    {
                        pinned.insert(id.to_owned());
                    }
                    for field in ["source", "filePath", "streamUrl"] {
                        if let Some(name) = s[field]
                            .as_str()
                            .and_then(|v| std::path::Path::new(v).file_stem())
                            .and_then(|n| n.to_str())
                        {
                            pinned.insert(name.into());
                        }
                    }
                }
                if let Some(track) = &row.track
                    && let Some(name) = std::path::Path::new(&track.portable_path)
                        .file_stem()
                        .and_then(|n| n.to_str())
                {
                    pinned.insert(name.to_owned());
                }
            }
        }
        let cache = self.network_sources.cache();
        Ok(cache
            .clear_unpinned_cache(cache.cache_root(), &pinned)
            .await?)
    }

    /// Enqueues or plays a remote [`NetworkEntry`] through [`PlaybackCoordinator`].
    ///
    /// When `use_custom_input_uri` is `true`, queues `twilight-network://entry/...` so `tae::Engine`
    /// decodes through [`CoreNetworkInputProvider`] (`SeekableInputStream`); otherwise resolves
    /// `NetworkPlaybackPlan` upfront (direct URL or `.part`-resumed cached local file).
    pub async fn play_network_entry(
        &self,
        entry: &NetworkEntry,
        prefer_cache: bool,
        use_custom_input_uri: bool,
        auto_play: bool,
    ) -> CoreResult<(PlaybackCoordinatorState, Option<NetworkPlaybackPlan>)> {
        self.cache_network_entries(std::slice::from_ref(entry));
        let (source, plan_opt) = if use_custom_input_uri {
            (
                build_network_entry_uri(&entry.profile_id, &entry.id, !prefer_cache),
                None,
            )
        } else {
            let plan = self
                .network_sources
                .resolve_playback(entry, prefer_cache)
                .await?;
            let src = match plan.mode {
                NetworkPlaybackMode::CachedFile => plan
                    .local_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| {
                        build_network_entry_uri(&entry.profile_id, &entry.id, false)
                    }),
                NetworkPlaybackMode::DirectUrl => plan
                    .url
                    .clone()
                    .unwrap_or_else(|| build_network_entry_uri(&entry.profile_id, &entry.id, true)),
                NetworkPlaybackMode::Stream => {
                    build_network_entry_uri(&entry.profile_id, &entry.id, true)
                }
            };
            (src, Some(plan))
        };

        let item = Self::network_queue_item(entry, source);
        let state = self.app.playback().enqueue_items(&[item], auto_play)?;
        self.refresh_remote_snapshot().await;
        Ok((state, plan_opt))
    }
}
