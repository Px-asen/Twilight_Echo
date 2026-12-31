//! NCM audio song cache mirroring `src/core/providers/ncmCache.ts`:
//! canonicalizes volatile CDN query strings into deterministic asset keys, schedules a
//! 30-second delayed prefetch timer on active playback, and enforces a 10-second `prepareAutoMixSong` deadline.

use crate::error::{PluginError, Result};
use crate::ncm::crypto::hex_lower;
use crate::proxy::{ProxyAwareHttpClient, SafeFetchOptions, read_stream_bounded_to_file};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use url::Url;

pub const NCM_DELAYED_CACHE_DELAY_MS: u64 = 30_000;
pub const NCM_AUTOMIX_PREPARE_TIMEOUT_MS: u64 = 10_000;
pub const MAX_CACHED_SONG_BYTES: u64 = 250 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CachedSongArtifact {
    pub asset_key: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
}

/// Computes a deterministic cache key independent of ephemeral CDN host tokens and signature params.
pub fn canonicalize_cdn_asset_key(track_id: &str, quality: &str, raw_url: &str) -> String {
    let path_part = Url::parse(raw_url)
        .map(|u| {
            let clean_path = u.path().trim();
            if let Some(dot) = clean_path.rfind('.') {
                let ext = &clean_path[dot + 1..];
                if ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return ext.to_ascii_lowercase();
                }
            }
            "bin".to_string()
        })
        .unwrap_or_else(|_| "bin".to_string());

    let mut hasher = Sha256::new();
    hasher.update(track_id.trim().as_bytes());
    hasher.update(b":");
    hasher.update(quality.trim().to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    format!("{}.{path_part}", &hex_lower(&digest)[..24])
}

/// Manages cached NCM media files on disk with 30-second deferred prefetch and bounded AutoMix preparation.
#[derive(Clone)]
pub struct NcmSongCache {
    cache_dir: PathBuf,
    delayed_delay: Duration,
    automix_timeout: Duration,
    allow_loopback_http: bool,
    pending_timers: Arc<Mutex<HashMap<String, JoinHandle<()>>>>,
    cached_index: Arc<Mutex<HashMap<String, CachedSongArtifact>>>,
}

impl NcmSongCache {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            delayed_delay: Duration::from_millis(NCM_DELAYED_CACHE_DELAY_MS),
            automix_timeout: Duration::from_millis(NCM_AUTOMIX_PREPARE_TIMEOUT_MS),
            allow_loopback_http: false,
            pending_timers: Arc::new(Mutex::new(HashMap::new())),
            cached_index: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_timings(mut self, delayed_delay: Duration, automix_timeout: Duration) -> Self {
        self.delayed_delay = delayed_delay;
        self.automix_timeout = automix_timeout;
        self
    }

    pub fn with_allow_loopback_http(mut self, allow: bool) -> Self {
        self.allow_loopback_http = allow;
        self
    }

    pub fn target_path_for(&self, track_id: &str, quality: &str, url: &str) -> (String, PathBuf) {
        let key = canonicalize_cdn_asset_key(track_id, quality, url);
        (key.clone(), self.cache_dir.join(key))
    }

    pub async fn get_cached(
        &self,
        track_id: &str,
        quality: &str,
        url: &str,
    ) -> Option<CachedSongArtifact> {
        let (key, path) = self.target_path_for(track_id, quality, url);
        if let Some(found) = self.cached_index.lock().await.get(&key).cloned()
            && found.path.is_file()
        {
            return Some(found);
        }
        if let Ok(meta) = fs::metadata(&path)
            && meta.is_file()
            && meta.len() > 0
        {
            let art = CachedSongArtifact {
                asset_key: key.clone(),
                path,
                size_bytes: meta.len(),
                sha256: String::new(),
            };
            self.cached_index.lock().await.insert(key, art.clone());
            return Some(art);
        }
        None
    }

    /// Cancels any pending 30-second delayed prefetch handle (e.g. when switching tracks early).
    pub async fn cancel_delayed(&self, track_id: &str) {
        if let Some(handle) = self.pending_timers.lock().await.remove(track_id) {
            handle.abort();
        }
    }

    /// Schedules background caching after `delayed_delay` (30s in production), aborting any prior timer for `track_id`.
    pub async fn schedule_delayed_cache(
        &self,
        http: ProxyAwareHttpClient,
        track_id: String,
        quality: String,
        url: String,
    ) {
        self.cancel_delayed(&track_id).await;
        let cache = self.clone();
        let tid = track_id.clone();
        let handle = tokio::spawn(async move {
            tokio::time::sleep(cache.delayed_delay).await;
            let _ = cache.cache_now(&http, &tid, &quality, &url).await;
        });
        self.pending_timers.lock().await.insert(track_id, handle);
    }

    /// Downloads and stores the audio stream for AutoMix within the 10-second preparation deadline.
    pub async fn prepare_auto_mix_song(
        &self,
        http: &ProxyAwareHttpClient,
        track_id: &str,
        quality: &str,
        url: &str,
    ) -> Result<CachedSongArtifact> {
        if let Some(existing) = self.get_cached(track_id, quality, url).await {
            return Ok(existing);
        }
        tokio::time::timeout(
            self.automix_timeout,
            self.cache_now(http, track_id, quality, url),
        )
        .await
        .map_err(|_| {
            PluginError::Timeout(format!(
                "prepareAutoMixSong timed out after {}ms",
                self.automix_timeout.as_millis()
            ))
        })?
    }

    pub async fn cache_now(
        &self,
        http: &ProxyAwareHttpClient,
        track_id: &str,
        quality: &str,
        url: &str,
    ) -> Result<CachedSongArtifact> {
        if let Some(existing) = self.get_cached(track_id, quality, url).await {
            return Ok(existing);
        }
        fs::create_dir_all(&self.cache_dir)?;
        let (key, dest_path) = self.target_path_for(track_id, quality, url);
        let secure = Url::parse(url).ok().as_ref().and_then(crate::mv_media::secure_ncm_audio);
        let resp = http
            .open_safe_stream(
                secure.as_ref().map_or(url, Url::as_str),
                SafeFetchOptions {
                    allow_loopback_http: self.allow_loopback_http,
                    max_bytes: MAX_CACHED_SONG_BYTES as usize,
                    max_redirects: 5,
                },
            )
            .await?;

        let (size_bytes, sha256) =
            read_stream_bounded_to_file(resp, &dest_path, MAX_CACHED_SONG_BYTES).await?;
        let artifact = CachedSongArtifact {
            asset_key: key.clone(),
            path: dest_path,
            size_bytes,
            sha256,
        };
        self.cached_index.lock().await.insert(key, artifact.clone());
        Ok(artifact)
    }

    pub async fn clear_all(&self) -> Result<()> {
        let mut timers = self.pending_timers.lock().await;
        for (_, h) in timers.drain() {
            h.abort();
        }
        self.cached_index.lock().await.clear();
        if self.cache_dir.exists() {
            for entry in fs::read_dir(&self.cache_dir)? {
                let entry = entry?;
                if entry.path().is_file() {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }
}

pub fn is_valid_audio_path(path: &Path) -> bool {
    path.is_file() && fs::metadata(path).is_ok_and(|m| m.len() > 0)
}
