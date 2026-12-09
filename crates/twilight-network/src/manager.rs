//! High-level orchestrator for network source profiles, connection testing,
//! directory browsing, bounded recursive scanning (depth 24 / 100k limit),
//! batch enrichment (`ENRICH_COMMIT_BATCH = 250`), playback planning, and search.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::adapters::{AdapterRegistry, NetworkSourceSession};
use crate::cache::NetworkCache;
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::metadata::enrich_network_entry;
use crate::store::{NetworkLibraryStore, NetworkProfileStore};
use crate::types::{
    NETWORK_SCAN_LIMITS, NetworkEntry, NetworkEntryKind, NetworkPlaybackMode, NetworkPlaybackPlan,
    NetworkScanLimits, NetworkSourceProfileInput, NetworkSourceProfileSummary,
    normalize_remote_path,
};
use crate::vault::{CredentialCodec, DefaultVaultCodec};

const ENRICH_COMMIT_BATCH: usize = 250;

/// Summary returned after scanning a directory tree on a network source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkScanReport {
    pub root_path: String,
    pub total_discovered: usize,
    pub audio_entries: usize,
    pub profile_audio_total: usize,
    pub truncated: bool,
}

/// Summary returned after enriching scanned audio entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkEnrichReport {
    pub attempted: usize,
    pub enriched: usize,
    pub failed: usize,
}

/// Unified manager coordinating profiles, sessions, caching, metadata enrichment, and search.
#[derive(Clone)]
pub struct NetworkSourcesManager {
    profiles: NetworkProfileStore,
    library: NetworkLibraryStore,
    registry: AdapterRegistry,
    cache: NetworkCache,
    cover_cache_dir: PathBuf,
}

impl NetworkSourcesManager {
    /// Creates a new manager storing files inside `data_dir` using the default OS credential vault.
    #[must_use]
    pub fn with_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref();
        Self::new(
            dir.join("network-sources").join("profiles.json"),
            dir.join("network-sources").join("library.json"),
            dir.join("network-cache"),
            dir.join("cover-cache"),
            Arc::new(DefaultVaultCodec::default()),
            AdapterRegistry::with_defaults(),
        )
    }

    /// Creates a manager with explicit paths, credential codec, and adapter registry.
    #[must_use]
    pub fn new(
        profiles_path: impl Into<PathBuf>,
        library_path: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
        cover_cache_dir: impl Into<PathBuf>,
        codec: Arc<dyn CredentialCodec>,
        registry: AdapterRegistry,
    ) -> Self {
        Self {
            profiles: NetworkProfileStore::new(profiles_path, codec),
            library: NetworkLibraryStore::new(library_path),
            registry,
            cache: NetworkCache::new(cache_dir),
            cover_cache_dir: cover_cache_dir.into(),
        }
    }

    /// Returns a reference to the cache manager.
    #[must_use]
    pub fn cache(&self) -> &NetworkCache {
        &self.cache
    }

    /// Returns the cover cache directory path.
    #[must_use]
    pub fn cover_cache_dir(&self) -> &Path {
        &self.cover_cache_dir
    }

    /// Lists all configured profiles with secret envelopes redacted.
    pub async fn list_profiles(&self) -> NetworkResult<Vec<NetworkSourceProfileSummary>> {
        self.profiles.list_redacted().await
    }

    /// Creates a new network profile.
    pub async fn create_profile(
        &self,
        input: NetworkSourceProfileInput,
    ) -> NetworkResult<NetworkSourceProfileSummary> {
        self.profiles.create_profile(input).await
    }

    /// Updates an existing network profile.
    pub async fn update_profile(
        &self,
        profile_id: &str,
        input: NetworkSourceProfileInput,
    ) -> NetworkResult<NetworkSourceProfileSummary> {
        self.profiles.update_profile(profile_id, input).await
    }

    /// Deletes a network profile and removes its indexed entries.
    pub async fn delete_profile(&self, profile_id: &str) -> NetworkResult<bool> {
        let removed = self.profiles.delete_profile(profile_id).await?;
        if removed {
            self.library.remove_profile(profile_id).await?;
        }
        Ok(removed)
    }

    /// Change only bookmarks; keep the stored vault envelope and every connection option.
    pub async fn toggle_bookmark(
        &self,
        id: &str,
        path: &str,
        remove_only: bool,
    ) -> NetworkResult<()> {
        let p = self.profiles.get_full(id).await?.ok_or_else(|| {
            NetworkError::source(NetworkSourceErrorCode::NotFound, "网络源已不存在")
        })?;
        let path = normalize_remote_path(path)?;
        let mut bookmarks = p.bookmarks;
        if bookmarks.contains(&path) {
            bookmarks.retain(|b| b != &path);
        } else if !remove_only {
            bookmarks.push(path);
        }
        self.update_profile(
            id,
            NetworkSourceProfileInput {
                id: None,
                name: p.name,
                protocol: p.protocol,
                host: p.host,
                port: p.port,
                base_path: Some(p.base_path),
                share_name: p.share_name,
                export_path: p.export_path,
                device_url: p.device_url,
                webdav_scheme: p.webdav_scheme,
                options: Some(p.options),
                bookmarks: Some(bookmarks),
                credential_kind: p.credential.kind,
                username: p.credential.username,
                private_key_path: p.credential.private_key_path,
                password: None,
                passphrase: None,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn remove_library_entry(&self, id: &str, entry_id: &str) -> NetworkResult<bool> {
        self.library.remove_entry(id, entry_id).await
    }

    pub async fn indexed_audio(&self) -> NetworkResult<Vec<NetworkEntry>> {
        Ok(self
            .library
            .load_all()
            .await?
            .into_values()
            .flat_map(|lib| lib.entries)
            .filter(|e| e.kind == NetworkEntryKind::Audio)
            .collect())
    }

    /// Opens an active session for `profile_id` with decrypted vault credentials.
    pub async fn open_session(
        &self,
        profile_id: &str,
    ) -> NetworkResult<Box<dyn NetworkSourceSession>> {
        let profile = self.profiles.get_full(profile_id).await?.ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::NotFound,
                format!("network profile '{profile_id}' not found"),
            )
        })?;
        let auth = self.profiles.resolve_auth(&profile)?;
        self.registry.connect(&profile, &auth).await
    }

    /// Tests connectivity and base path availability for `profile_id`.
    pub async fn test_connection(&self, profile_id: &str) -> NetworkResult<()> {
        let session = self.open_session(profile_id).await?;
        let _ = session.close().await;
        Ok(())
    }

    /// Lists immediate entries of `remote_path` (defaults to the profile's `base_path`).
    pub async fn list_directory(
        &self,
        profile_id: &str,
        remote_path: Option<&str>,
    ) -> NetworkResult<Vec<NetworkEntry>> {
        let profile = self.profiles.get_full(profile_id).await?.ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::NotFound,
                format!("network profile '{profile_id}' not found"),
            )
        })?;
        let target = match remote_path {
            Some(p) => normalize_remote_path(p)?,
            None => normalize_remote_path(&profile.base_path)?,
        };
        let auth = self.profiles.resolve_auth(&profile)?;
        let session = self.registry.connect(&profile, &auth).await?;
        let listed = session.list(&target).await;
        let _ = session.close().await;
        listed
    }

    /// Recursively scans `remote_path` via breadth-first traversal bounded by `limits`.
    pub async fn scan_directory(
        &self,
        profile_id: &str,
        remote_path: Option<&str>,
        limits: Option<NetworkScanLimits>,
    ) -> NetworkResult<NetworkScanReport> {
        let profile = self.profiles.get_full(profile_id).await?.ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::NotFound,
                format!("network profile '{profile_id}' not found"),
            )
        })?;
        let root_path = match remote_path {
            Some(p) => normalize_remote_path(p)?,
            None => normalize_remote_path(&profile.base_path)?,
        };
        let limits = limits.unwrap_or(NETWORK_SCAN_LIMITS);
        let auth = self.profiles.resolve_auth(&profile)?;
        let session = self.registry.connect(&profile, &auth).await?;

        let mut visited_dirs: HashSet<String> = HashSet::from([root_path.clone()]);
        let mut queue: VecDeque<(String, usize)> = VecDeque::from([(root_path.clone(), 0)]);
        let mut discovered: Vec<NetworkEntry> = Vec::new();
        let mut truncated = false;

        let scan_res: NetworkResult<()> = async {
            while let Some((dir, depth)) = queue.pop_front() {
                if discovered.len() >= limits.max_entries {
                    truncated = true;
                    break;
                }
                let children = session.list(&dir).await?;
                for child in children {
                    if discovered.len() >= limits.max_entries {
                        truncated = true;
                        break;
                    }
                    let is_folder = child.kind == NetworkEntryKind::Folder;
                    let child_path = child.remote_path.clone();
                    discovered.push(child);
                    if is_folder
                        && depth < limits.max_depth
                        && visited_dirs.insert(child_path.clone())
                    {
                        queue.push_back((child_path, depth + 1));
                    }
                }
            }
            Ok(())
        }
        .await;

        let _ = session.close().await;
        scan_res?;

        let audio_entries = discovered
            .iter()
            .filter(|e| e.kind == NetworkEntryKind::Audio)
            .count();
        let total_discovered = discovered.len();
        let committed=self.library
            .replace_scan_root(profile_id, &root_path, discovered)
            .await?;

        Ok(NetworkScanReport {
            root_path,
            total_discovered,
            profile_audio_total: committed.iter().filter(|e|e.kind==NetworkEntryKind::Audio).count(),
            audio_entries,
            truncated,
        })
    }

    /// Enriches un-enriched audio entries in `profile_id` via bounded head/tail reads,
    /// committing updates every `250` items (`ENRICH_COMMIT_BATCH`).
    pub async fn enrich_library(
        &self,
        profile_id: &str,
        force: bool,
    ) -> NetworkResult<NetworkEnrichReport> {
        let all = self.library.load_all().await?;
        let Some(profile_lib) = all.get(profile_id) else {
            return Ok(NetworkEnrichReport {
                attempted: 0,
                enriched: 0,
                failed: 0,
            });
        };

        let targets: Vec<NetworkEntry> = profile_lib
            .entries
            .iter()
            .filter(|entry| {
                entry.kind == NetworkEntryKind::Audio
                    && (force
                        || entry
                            .metadata
                            .as_ref()
                            .and_then(|m| m.enriched_at.as_ref())
                            .is_none())
            })
            .cloned()
            .collect();

        if targets.is_empty() {
            return Ok(NetworkEnrichReport {
                attempted: 0,
                enriched: 0,
                failed: 0,
            });
        }

        let session = self.open_session(profile_id).await?;
        let mut attempted = 0usize;
        let mut enriched = 0usize;
        let mut failed = 0usize;
        let mut batch = Vec::with_capacity(ENRICH_COMMIT_BATCH);

        for mut entry in targets {
            attempted += 1;
            match enrich_network_entry(session.as_ref(), &entry, &self.cover_cache_dir).await {
                Ok(meta) => {
                    entry.metadata = Some(meta);
                    batch.push(entry);
                    enriched += 1;
                    if batch.len() >= ENRICH_COMMIT_BATCH {
                        self.library.upsert_entries(profile_id, &batch).await?;
                        batch.clear();
                    }
                }
                Err(_) => {
                    failed += 1;
                }
            }
        }

        let _ = session.close().await;
        if !batch.is_empty() {
            self.library.upsert_entries(profile_id, &batch).await?;
        }

        Ok(NetworkEnrichReport {
            attempted,
            enriched,
            failed,
        })
    }

    /// Resolves how to play `entry`: prefers a safe direct URL (anonymous WebDAV / DLNA),
    /// otherwise caches into `NetworkCache` (with `.part` resume) and returns `CachedFile`.
    pub async fn resolve_playback(
        &self,
        entry: &NetworkEntry,
        prefer_cache: bool,
    ) -> NetworkResult<NetworkPlaybackPlan> {
        let session = self.open_session(&entry.profile_id).await?;
        let res = async {
            if !prefer_cache && let Some(direct_url) = session.resolve_playback_url(entry).await? {
                return Ok(NetworkPlaybackPlan {
                    mode: NetworkPlaybackMode::DirectUrl,
                    url: Some(direct_url),
                    local_path: None,
                    mime_type: entry.mime_type.clone(),
                    entry: entry.clone(),
                });
            }

            let local_path = self
                .cache
                .download_entry_to_cache(session.as_ref(), entry)
                .await?;
            Ok(NetworkPlaybackPlan {
                mode: NetworkPlaybackMode::CachedFile,
                url: None,
                local_path: Some(local_path),
                mime_type: entry.mime_type.clone(),
                entry: entry.clone(),
            })
        }
        .await;
        let _ = session.close().await;
        res
    }

    /// Searches indexed audio entries across one or all profiles.
    pub async fn search_library(
        &self,
        profile_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> NetworkResult<Vec<NetworkEntry>> {
        self.library.search(profile_id, query, limit).await
    }
}
