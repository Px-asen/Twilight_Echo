use super::*;

/// URI scheme used to feed `twilight-network` entries directly through [`CoreNetworkInputProvider`].
pub const TWILIGHT_NETWORK_URI_SCHEME: &str = "twilight-network://";

/// Builds a canonical `twilight-network://entry/<profile_id>/<entry_id>` URI for queue items.
#[must_use]
pub fn build_network_entry_uri(profile_id: &str, entry_id: &str, stream_only: bool) -> String {
    let base = format!("twilight-network://entry/{profile_id}/{entry_id}");
    if stream_only {
        format!("{base}?stream=1")
    } else {
        base
    }
}

/// Parses `twilight-network://entry/<profile_id>/<entry_id>` (or `twilight-network://<profile_id>/<entry_id>`).
/// Returns `Some((profile_id, entry_id, force_stream))` if well-formed.
#[must_use]
pub fn parse_network_entry_uri(uri: &str) -> Option<(String, String, bool)> {
    let trimmed = uri.trim();
    let rest = trimmed.strip_prefix(TWILIGHT_NETWORK_URI_SCHEME)?;
    let (path_part, query_part) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let segments: Vec<&str> = path_part
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let (profile_id, entry_id) = match segments.as_slice() {
        ["entry", pid, eid] => (*pid, *eid),
        [pid, eid] => (*pid, *eid),
        _ => return None,
    };
    let force_stream = query_part
        .map(|q| {
            q.split('&')
                .any(|kv| matches!(kv, "stream=1" | "stream=true" | "mode=stream"))
        })
        .unwrap_or(false);
    Some((profile_id.to_string(), entry_id.to_string(), force_stream))
}

impl CoreNetworkInputProvider {
    pub(super) fn from_config(
        config: &TwilightRuntimeConfig,
        io_runtime: Arc<IoRuntimeGuard>,
    ) -> Self {
        let vault = config
            .network_vault
            .clone()
            .unwrap_or_else(|| Arc::new(DefaultVaultCodec::default()));
        let registry = config
            .network_registry
            .clone()
            .unwrap_or_else(AdapterRegistry::with_defaults);
        let root = config.paths.data_dir.join("network-sources");
        let library_path = root.join("library.json");
        let network_sources = Arc::new(NetworkSourcesManager::new(
            root.join("profiles.json"),
            &library_path,
            config.paths.cache_dir.join("network-cache"),
            &config.paths.cover_cache_dir,
            vault,
            registry,
        ));
        Self {
            provider_audio: Default::default(),
            network_sources,
            library_store: NetworkLibraryStore::new(&library_path),
            entries_cache: Default::default(),
            io_runtime,
            decoder_host: std::sync::OnceLock::new(),
        }
    }

    fn run_io_static<F, T>(&self, fut: F) -> Option<T>
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.io_runtime.run_blocking(fut)
    }

    fn lookup_entry(&self, profile_id: &str, entry_id: &str) -> Option<NetworkEntry> {
        let key = network_entry_cache_key(profile_id, entry_id);
        if let Some(hit) = self.entries_cache.read().get(&key).cloned() {
            return Some(hit);
        }

        let store = self.library_store.clone();
        let loaded = self
            .run_io_static(async move { store.load_all().await })?
            .ok()?;
        let mut cache = self.entries_cache.write();
        let mut found = None;
        for (pid, lib) in loaded {
            for entry in lib.entries {
                if pid == profile_id && entry.id == entry_id {
                    found = Some(entry.clone());
                }
                cache.insert(network_entry_cache_key(&pid, &entry.id), entry);
            }
        }
        found
    }

    /// Resolves and opens `uri` as a [`SeekableInputStream`] outside or inside an async context.
    pub fn open_network_stream(&self, uri: &str) -> Option<Box<dyn SeekableInputStream>> {
        let (profile_id, entry_id, force_stream) = parse_network_entry_uri(uri)?;
        let entry = self.lookup_entry(&profile_id, &entry_id)?;

        if !force_stream {
            let mgr = Arc::clone(&self.network_sources);
            let entry_cached = entry.clone();
            if let Some(Ok(NetworkPlaybackPlan {
                mode: NetworkPlaybackMode::CachedFile,
                local_path: Some(path),
                ..
            })) =
                self.run_io_static(async move { mgr.resolve_playback(&entry_cached, true).await })
                && let Ok(local_stream) = LocalFileSeekableStream::open(path)
            {
                return Some(Box::new(local_stream));
            }
        }

        let mgr = Arc::clone(&self.network_sources);
        let pid = entry.profile_id.clone();
        let remote_path = entry.remote_path.clone();
        let opened = self.run_io_static(async move {
            let session = mgr.open_session(&pid).await.ok()?;
            let initial_stream = session.read_stream(&remote_path, 0).await.ok()?;
            Some((session, initial_stream))
        })?;
        let (session, initial_stream) = opened?;

        Some(Box::new(RemoteSessionSeekableStream {
            entry,
            session: Arc::from(session),
            state: SyncMutex::new(RemoteStreamCursor {
                stream: Some(initial_stream),
                cursor_pos: 0,
            }),
            io_runtime: Arc::clone(&self.io_runtime),
            cancelled: Arc::new(AtomicBool::new(false)),
        }))
    }
}

impl InputProvider for CoreNetworkInputProvider {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        let path = Path::new(source);
        if path.is_absolute() && let Some(host) = self.decoder_host.get() && host.supports(path) {
            return host.open(path).map_err(|error| warn!(%error, "decoder open failed")).ok();
        }
        if source.starts_with("twilight-provider://audio/") {
            return self.provider_audio.get()?.open(source);
        }
        if !source.trim_start().starts_with(TWILIGHT_NETWORK_URI_SCHEME) {
            return None;
        }
        self.open_network_stream(source)
    }
}

pub(super) struct LocalFileSeekableStream {
    path: PathBuf,
    size_bytes: i64,
    file: SyncMutex<File>,
    cancelled: AtomicBool,
}

impl LocalFileSeekableStream {
    pub(super) fn open(path: PathBuf) -> std::io::Result<Self> {
        let mut file = File::open(&path)?;
        let len = file.seek(SeekFrom::End(0))? as i64;
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            path,
            size_bytes: len,
            file: SyncMutex::new(file),
            cancelled: AtomicBool::new(false),
        })
    }
}

impl SeekableInputStream for LocalFileSeekableStream {
    fn size(&self) -> i64 {
        self.size_bytes
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        let mut guard = self.file.lock();
        if guard.seek(SeekFrom::Start(offset)).is_err() {
            return -1;
        }
        match guard.read(dst) {
            Ok(n) => i32::try_from(n).unwrap_or(i32::MAX),
            Err(_) => -1,
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn local_path(&self) -> Option<&Path> {
        Some(&self.path)
    }
}

struct RemoteStreamCursor {
    stream: Option<NetworkByteStream>,
    cursor_pos: u64,
}

struct RemoteSessionSeekableStream {
    entry: NetworkEntry,
    session: Arc<dyn NetworkSourceSession>,
    state: SyncMutex<RemoteStreamCursor>,
    io_runtime: Arc<IoRuntimeGuard>,
    cancelled: Arc<AtomicBool>,
}

impl SeekableInputStream for RemoteSessionSeekableStream {
    fn size(&self) -> i64 {
        self.entry
            .size_bytes
            .and_then(|s| i64::try_from(s).ok())
            .unwrap_or(-1)
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        if dst.is_empty() {
            return 0;
        }
        let mut guard = self.state.lock();
        let RemoteStreamCursor { stream, cursor_pos } = &mut *guard;
        if *cursor_pos != offset || stream.is_none() {
            *stream = None;
            let session = Arc::clone(&self.session);
            let remote_path = self.entry.remote_path.clone();
            let Some(reopened) = self
                .io_runtime
                .run_blocking(async move { session.read_stream(&remote_path, offset).await })
            else {
                return -1;
            };
            match reopened {
                Ok(next_stream) => {
                    *stream = Some(next_stream);
                    *cursor_pos = offset;
                }
                Err(_) => return -1,
            }
        }

        let Some(mut active_stream) = stream.take() else {
            return -1;
        };

        let wanted = dst.len();
        let cancelled = Arc::clone(&self.cancelled);
        let Some((returned_stream, total, read_res)) = self.io_runtime.run_blocking(async move {
            let mut buf = vec![0u8; wanted];
            let mut total = 0usize;
            while total < wanted {
                if cancelled.load(Ordering::Acquire) {
                    return (Some(active_stream), total, Err(()));
                }
                match active_stream.read(&mut buf[total..]).await {
                    Ok(0) => break,
                    Ok(n) => total += n,
                    Err(_) => return (None, total, Ok(buf)),
                }
            }
            (Some(active_stream), total, Ok(buf))
        }) else {
            return -1;
        };

        *stream = returned_stream;
        match read_res {
            Ok(buf) => {
                if total > 0 {
                    dst[..total].copy_from_slice(&buf[..total]);
                    *cursor_pos = cursor_pos.saturating_add(total as u64);
                }
                i32::try_from(total).unwrap_or(i32::MAX)
            }
            Err(()) => -1,
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for RemoteSessionSeekableStream {
    fn drop(&mut self) {
        let session = Arc::clone(&self.session);
        self.io_runtime.spawn(async move {
            let _ = session.close().await;
        });
    }
}

pub(super) fn network_entry_cache_key(profile_id: &str, entry_id: &str) -> String {
    format!("{profile_id}\0{entry_id}")
}
