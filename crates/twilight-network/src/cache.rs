//! Resumable `.part` stream cache with per-target serialization, directory clear
//! barriers protecting active writers, symlink containment guards, and unpinned cleanup.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, RwLock};

use crate::adapters::NetworkSourceSession;
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{NetworkEntry, extension_lower};

const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const MAX_CACHE_EXTENSION_LEN: usize = 12;

/// Persistent local cache manager for remote audio streams (`<cacheRoot>/<entry.id><ext>`).
#[derive(Clone)]
pub struct NetworkCache {
    cache_root: PathBuf,
    directory_barrier: Arc<RwLock<()>>,
    target_locks: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
}

impl NetworkCache {
    /// Creates a cache manager rooted at `cache_root`.
    #[must_use]
    pub fn new(cache_root: impl Into<PathBuf>) -> Self {
        Self {
            cache_root: cache_root.into(),
            directory_barrier: Arc::new(RwLock::new(())),
            target_locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns the root cache directory.
    #[must_use]
    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Computes the deterministic local cache path for `entry` and verifies containment.
    pub fn cache_path_for_entry(&self, entry: &NetworkEntry) -> NetworkResult<PathBuf> {
        validate_cache_id(&entry.id)?;
        let ext = safe_cache_extension(&entry.name);
        let file_name = format!("{}{ext}", entry.id);
        Ok(self.cache_root.join(file_name))
    }

    /// Ensures `entry` is cached locally, resuming any valid `.part` file and recovering
    /// automatically if the server ignores or rejects HTTP `Range` / `REST`.
    pub async fn download_entry_to_cache(
        &self,
        session: &dyn NetworkSourceSession,
        entry: &NetworkEntry,
    ) -> NetworkResult<PathBuf> {
        let _active_guard = self.directory_barrier.read().await;
        self.ensure_safe_directory(&self.cache_root).await?;

        let target_path = self.cache_path_for_entry(entry)?;
        self.assert_path_within_root(&self.cache_root, &target_path)?;
        let part_path = PathBuf::from(format!("{}.part", target_path.display()));
        self.assert_path_within_root(&self.cache_root, &part_path)?;

        let target_lock = self.target_mutex(&target_path).await;
        let _entry_guard = target_lock.lock().await;

        if let Some(hit) = self
            .check_existing_complete(&target_path, entry.size_bytes)
            .await?
        {
            return Ok(hit);
        }

        let mut resume_from = self
            .inspect_partial_offset(&part_path, &target_path, entry.size_bytes)
            .await?;
        if let Some(promoted) = self
            .check_existing_complete(&target_path, entry.size_bytes)
            .await?
        {
            return Ok(promoted);
        }

        for attempt in 0..2 {
            match self
                .stream_into_part(session, entry, &part_path, resume_from)
                .await
            {
                Ok(written_bytes) => {
                    if let Some(expected) = entry.size_bytes
                        && written_bytes != expected
                    {
                        if written_bytes > expected && resume_from > 0 && attempt == 0 {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            resume_from = 0;
                            continue;
                        }
                        if written_bytes > expected {
                            let _ = tokio::fs::remove_file(&part_path).await;
                        }
                        return Err(NetworkError::source(
                            NetworkSourceErrorCode::Network,
                            format!(
                                "cached transfer size mismatch for '{}': got {written_bytes} bytes, expected {expected}",
                                entry.remote_path
                            ),
                        ));
                    }
                    promote_part_file(&part_path, &target_path).await?;
                    return Ok(target_path);
                }
                Err(NetworkError::ResumeUnsupported { .. }) if resume_from > 0 && attempt == 0 => {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    resume_from = 0;
                }
                Err(err) => return Err(err),
            }
        }

        Err(NetworkError::source(
            NetworkSourceErrorCode::Network,
            format!("failed to download '{}'", entry.remote_path),
        ))
    }

    /// Computes total regular file bytes inside `dir` (returns `0` if `dir` does not exist).
    pub async fn get_directory_size(&self, dir: &Path) -> NetworkResult<u64> {
        if tokio::fs::symlink_metadata(dir).await.is_err() {
            return Ok(0);
        }
        self.ensure_safe_directory(dir).await?;
        let mut total = 0u64;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(cur) = stack.pop() {
            let mut reader = tokio::fs::read_dir(&cur).await?;
            while let Some(item) = reader.next_entry().await? {
                let meta = tokio::fs::symlink_metadata(item.path()).await?;
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    stack.push(item.path());
                } else {
                    total = total.saturating_add(meta.len());
                }
            }
        }
        Ok(total)
    }

    /// Size and file count of the flat playback cache; never follow links.
    pub async fn usage(&self) -> NetworkResult<(u64, usize)> {
        let mut read = match tokio::fs::read_dir(&self.cache_root).await {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((0, 0)),
            Err(e) => return Err(e.into()),
        };
        self.ensure_safe_directory(&self.cache_root).await?;
        let mut bytes = 0;
        let mut count = 0;
        while let Some(entry) = read.next_entry().await? {
            let meta = tokio::fs::symlink_metadata(entry.path()).await?;
            if meta.file_type().is_file() {
                bytes += meta.len();
                count += 1;
            }
        }
        Ok((bytes, count))
    }

    /// Waits for active transfers to finish via the clear barrier, then deletes all files in `dir`.
    pub async fn clear_directory(&self, dir: &Path) -> NetworkResult<u64> {
        let _clear_guard = self.directory_barrier.write().await;
        if tokio::fs::symlink_metadata(dir).await.is_err() {
            return Ok(0);
        }
        self.ensure_safe_directory(dir).await?;
        let mut freed = 0u64;
        let mut reader = tokio::fs::read_dir(dir).await?;
        while let Some(item) = reader.next_entry().await? {
            let path = item.path();
            let meta = tokio::fs::symlink_metadata(&path).await?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let sub_size = Box::pin(self.get_directory_size(&path)).await?;
                tokio::fs::remove_dir_all(&path).await?;
                freed = freed.saturating_add(sub_size);
            } else {
                tokio::fs::remove_file(&path).await?;
                freed = freed.saturating_add(meta.len());
            }
        }
        Ok(freed)
    }

    /// Clears unpinned entries (and their `.part` files) under `dir` while preserving `pinned_entry_ids`.
    pub async fn clear_unpinned_cache(
        &self,
        dir: &Path,
        pinned_entry_ids: &HashSet<String>,
    ) -> NetworkResult<u64> {
        let _clear_guard = self.directory_barrier.write().await;
        if tokio::fs::symlink_metadata(dir).await.is_err() {
            return Ok(0);
        }
        self.ensure_safe_directory(dir).await?;

        let mut freed = 0u64;
        let mut reader = tokio::fs::read_dir(dir).await?;
        while let Some(item) = reader.next_entry().await? {
            let path = item.path();
            let meta = tokio::fs::symlink_metadata(&path).await?;
            if meta.file_type().is_symlink() || meta.is_dir() {
                continue;
            }
            let file_name = item.file_name().to_string_lossy().into_owned();
            let entry_id = extract_entry_id_from_filename(&file_name);
            if pinned_entry_ids.contains(entry_id) {
                continue;
            }
            tokio::fs::remove_file(&path).await?;
            freed = freed.saturating_add(meta.len());
        }
        Ok(freed)
    }

    async fn target_mutex(&self, path: &Path) -> Arc<Mutex<()>> {
        let mut guard = self.target_locks.lock().await;
        guard
            .entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    async fn ensure_safe_directory(&self, dir: &Path) -> NetworkResult<()> {
        match tokio::fs::symlink_metadata(dir).await {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(NetworkError::InvalidInput(format!(
                        "cache directory '{}' cannot be a symbolic link",
                        dir.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(NetworkError::InvalidInput(format!(
                        "cache path '{}' exists and is not a directory",
                        dir.display()
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tokio::fs::create_dir_all(dir).await?;
            }
            Err(err) => return Err(NetworkError::Io(err)),
        }
        Ok(())
    }

    fn assert_path_within_root(&self, root: &Path, candidate: &Path) -> NetworkResult<()> {
        let canon_root = std::fs::canonicalize(root)?;
        let parent = candidate.parent().ok_or_else(|| {
            NetworkError::InvalidInput("cache file path missing parent directory".to_owned())
        })?;
        let canon_parent = std::fs::canonicalize(parent)?;
        if canon_parent != canon_root {
            return Err(NetworkError::InvalidInput(format!(
                "cache path '{}' escapes cache root '{}'",
                candidate.display(),
                canon_root.display()
            )));
        }
        Ok(())
    }

    async fn check_existing_complete(
        &self,
        target_path: &Path,
        expected_size: Option<u64>,
    ) -> NetworkResult<Option<PathBuf>> {
        match tokio::fs::symlink_metadata(target_path).await {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(NetworkError::InvalidInput(format!(
                        "cached file '{}' cannot be a symbolic link",
                        target_path.display()
                    )));
                }
                let valid = meta.is_file()
                    && meta.len() > 0
                    && expected_size.is_none_or(|exp| meta.len() == exp);
                if valid {
                    return Ok(Some(target_path.to_path_buf()));
                }
                let _ = tokio::fs::remove_file(target_path).await;
                Ok(None)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(NetworkError::Io(err)),
        }
    }

    async fn inspect_partial_offset(
        &self,
        part_path: &Path,
        target_path: &Path,
        expected_size: Option<u64>,
    ) -> NetworkResult<u64> {
        let Ok(meta) = tokio::fs::symlink_metadata(part_path).await else {
            return Ok(0);
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            let _ = tokio::fs::remove_file(part_path).await;
            return Ok(0);
        }
        let len = meta.len();
        if len == 0 {
            return Ok(0);
        }
        if let Some(expected) = expected_size {
            if len == expected {
                promote_part_file(part_path, target_path).await?;
                return Ok(0);
            }
            if len > expected {
                let _ = tokio::fs::remove_file(part_path).await;
                return Ok(0);
            }
        }
        Ok(len)
    }

    async fn stream_into_part(
        &self,
        session: &dyn NetworkSourceSession,
        entry: &NetworkEntry,
        part_path: &Path,
        resume_from: u64,
    ) -> NetworkResult<u64> {
        let mut reader = session.read_stream(&entry.remote_path, resume_from).await?;

        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true);
        if resume_from > 0 {
            opts.append(true);
        } else {
            opts.truncate(true);
        }
        let mut file = opts.open(part_path).await?;
        let mut total_written = resume_from;
        let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];

        loop {
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if let Some(expected) = entry.size_bytes
                && total_written > expected
            {
                drop(file);
                return Ok(total_written);
            }
            file.write_all(&buf[..n]).await?;
        }

        file.flush().await?;
        file.sync_all().await?;
        Ok(total_written)
    }
}

async fn promote_part_file(part_path: &Path, target_path: &Path) -> NetworkResult<()> {
    if tokio::fs::metadata(target_path).await.is_ok() {
        let _ = tokio::fs::remove_file(target_path).await;
    }
    tokio::fs::rename(part_path, target_path).await?;
    Ok(())
}

fn validate_cache_id(id: &str) -> NetworkResult<()> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(NetworkError::InvalidInput(format!(
            "unsafe cache entry id '{id}'"
        )));
    }
    Ok(())
}

fn safe_cache_extension(name: &str) -> String {
    match extension_lower(name) {
        Some(ext)
            if ext.len() <= MAX_CACHE_EXTENSION_LEN
                && ext.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            format!(".{ext}")
        }
        _ => String::new(),
    }
}

fn extract_entry_id_from_filename(file_name: &str) -> &str {
    let without_part = file_name.strip_suffix(".part").unwrap_or(file_name);
    match without_part.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => without_part,
    }
}
