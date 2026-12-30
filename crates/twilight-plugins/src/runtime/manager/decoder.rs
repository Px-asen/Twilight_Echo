use super::*;
use crate::runtime::filesystem::canonical_allowed;
use std::io::Read;

impl PluginManager {
    pub fn decoder_supports(&self, path: &Path) -> bool {
        self.inner
            .decoder_index
            .read()
            .unwrap()
            .iter()
            .any(|d| matches_path(d, path))
    }

    pub fn decoder_extensions(&self) -> Vec<String> {
        self.inner
            .decoder_index
            .read()
            .unwrap()
            .iter()
            .flat_map(|d| d.extensions.iter().cloned())
            .collect()
    }

    /// Resolve on the scanner/input thread, never on the JS executor.
    pub fn select_decoder(&self, path: &Path) -> Result<TwilightDecoderRegistration> {
        let candidates: Vec<_> = self
            .inner
            .decoder_index
            .read()
            .unwrap()
            .iter()
            .filter(|d| matches_path(d, path))
            .cloned()
            .collect();
        let allowed = canonical_allowed(path, &self.inner.host_services.decoder_library_roots())?;
        let mut header = Vec::new();
        if candidates.first().is_some_and(|d| !d.magic.is_empty()) {
            fs::File::open(allowed)?.take(64).read_to_end(&mut header)?;
        }
        candidates
            .into_iter()
            .find(|d| {
                d.magic.is_empty()
                    || d.magic.iter().any(|magic| {
                        header.starts_with(magic.as_bytes())
                            || (magic.len().is_multiple_of(2)
                                && magic.is_ascii()
                                && magic.len() / 2 <= header.len()
                                && (0..magic.len() / 2).all(|i| {
                                    u8::from_str_radix(&magic[2 * i..2 * i + 2], 16).ok()
                                        == Some(header[i])
                                }))
                    })
            })
            .ok_or_else(|| PluginError::InvalidInput("no decoder matches the file header".into()))
    }

    pub async fn decoder_session(
        &self,
        route: TwilightDecoderRegistration,
    ) -> Result<DecoderSession> {
        let lease = DecoderLease {
            tracker: self.inner.idle_tracker.clone(),
            route,
        };
        let id = &lease.route.plugin_id;
        lease.tracker.lock().unwrap().begin_rpc(id, now_ms());
        let runtime = self.get_active_runtime(id).await?;
        if !self
            .inner
            .decoder_index
            .read()
            .unwrap()
            .contains(&lease.route)
        {
            return Err(PluginError::Aborted("decoder registration changed".into()));
        }
        Ok(DecoderSession { runtime, lease })
    }
}

fn matches_path(d: &TwilightDecoderRegistration, path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            d.extensions
                .iter()
                .any(|s| s[1..].eq_ignore_ascii_case(ext))
        })
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

struct DecoderLease {
    tracker: Arc<std::sync::Mutex<PluginHostIdleTracker>>,
    route: TwilightDecoderRegistration,
}

impl Drop for DecoderLease {
    fn drop(&mut self) {
        self.tracker
            .lock()
            .unwrap()
            .end_rpc(&self.route.plugin_id, now_ms());
    }
}

/// Keep the original instance awake until close, including while playback is paused.
pub struct DecoderSession {
    runtime: ActivePluginRuntime,
    lease: DecoderLease,
}

impl DecoderSession {
    pub async fn call(&self, method: &str, args: &[Value]) -> Result<Value> {
        if !matches!(method, "probe" | "open" | "readAt" | "close") {
            return Err(PluginError::InvalidInput("unknown decoder method".into()));
        }
        self.runtime
            .decoder_call(
                &self.lease.route.id,
                method,
                args,
                Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
            )
            .await
    }
}
