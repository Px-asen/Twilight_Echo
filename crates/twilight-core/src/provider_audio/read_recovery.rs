//! Resolve interrupted NCM ranges before the decoder sees a partial packet.
use super::{
    Host, INTERNAL_NCM_PLUGIN_ID, MediaReader, Record, RecordingSource, media_http_status,
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::sync::Mutex;
use twilight_plugins::mv_media::{GrantedMedia, MediaRangeFailure};

// The native decoder's remote read deadline is ten seconds. Leave room for
// the host callback, a same-offset retry and a single signed URL renewal.
const PAGE_TIMEOUT: Duration = Duration::from_secs(3);
const RECOVERY_TIMEOUT: Duration = Duration::from_secs(6);

pub(super) struct Remote {
    pub(super) len: u64,
    pub(super) media: GrantedMedia,
    pub(super) failed: AtomicBool,
    claimed: AtomicBool,
    ncm_context: Option<String>,
    // Preload, probe and playback may share this grant. Publish the replacement
    // only once it has delivered the missing range from the same recording.
    reader: Mutex<MediaReader>,
}

impl Remote {
    pub(super) fn new(
        media: GrantedMedia,
        reader: MediaReader,
        ncm_context: Option<String>,
        claimed: bool,
    ) -> Self {
        let reader = if ncm_context.is_some() {
            reader.with_range_timeout(PAGE_TIMEOUT)
        } else {
            reader
        };
        Self {
            len: reader.byte_len(),
            media,
            failed: AtomicBool::new(false),
            claimed: AtomicBool::new(claimed),
            ncm_context,
            reader: Mutex::new(reader),
        }
    }

    pub(super) fn claim_reader(&self) -> bool {
        // NCM owns verified range replacement. Other providers only share the
        // primed reader with the first decoder: a cached packet may be corrupt.
        self.ncm_context.is_some() || !self.claimed.swap(true, Ordering::AcqRel)
    }

    pub(super) fn read_error(&self) -> i32 {
        if self.ncm_context.is_some() {
            // SeekableInput::kProviderRecoveryExhausted: a decoder reopen must
            // not bypass NCM's request budget or media verification.
            return -2;
        }
        self.failed.store(true, Ordering::Release);
        -1
    }

    pub(super) async fn read(
        &self,
        host: &Host,
        record: &Record,
        offset: u64,
        buf: &mut [u8],
    ) -> Option<usize> {
        let mut reader = self.reader.lock().await;
        let error = match reader.read_at(offset, buf).await {
            Ok(n) => return Some(n),
            Err(error) => error,
        };
        let binding = &record.binding;
        let requested = buf.len();
        let log = |phase: &str, attempt: &str, err: &io::Error| {
            if let Some(path) = host.diagnostics.get() {
                let range = MediaRangeFailure::from_io(err);
                crate::audio_diagnostics::record_recovery(
                    path,
                    "provider.audio.read",
                    serde_json::json!({
                        "phase": phase, "provider": binding.provider_id, "attempt": attempt,
                        "offset": offset, "requestedBytes": requested, "totalBytes": self.len,
                        "rangeStart": range.map(|r| r.start), "rangeEnd": range.map(|r| r.end),
                        "receivedBytes": range.map(|r| r.received),
                        "httpStatus": range.and_then(|r| r.status).or_else(|| media_http_status(err)),
                        "error": err.to_string(),
                    }),
                );
            }
        };
        let Some((context, failure)) = self
            .ncm_context
            .as_deref()
            .zip(MediaRangeFailure::from_io(&error))
            .filter(|(_, failure)| failure.renewable())
        else {
            log("failed", "read", &error);
            return None;
        };
        let retry = failure.retryable();
        let mut attempt = "read";
        let mut last = error;
        let recover = async {
            if retry {
                log("retrying", attempt, &last);
                attempt = "retry";
                match reader.read_at(offset, buf).await {
                    Ok(n) => return Ok(n),
                    Err(e)
                        if MediaRangeFailure::from_io(&e)
                            .is_some_and(MediaRangeFailure::renewable) =>
                    {
                        last = e
                    }
                    Err(e) => return Err(e),
                }
            }
            log("renewing", attempt, &last);
            attempt = "renew";
            let fresh = host.renew_ncm(record, context).await?;
            fresh.verify_resume(&reader, offset).await?;
            let n = fresh.read_at(offset, buf).await?;
            host.check_ncm(&binding.provider_id, context).await?;
            *reader = fresh;
            Ok(n)
        };
        match tokio::time::timeout(RECOVERY_TIMEOUT, recover).await {
            Ok(Ok(n)) => {
                log("recovered", attempt, &last);
                Some(n)
            }
            Ok(Err(e)) => {
                log("failed", attempt, &e);
                None
            }
            Err(_) => {
                log(
                    "failed",
                    attempt,
                    &io::Error::new(io::ErrorKind::TimedOut, "media recovery timed out"),
                );
                None
            }
        }
    }
}

impl Host {
    async fn check_ncm(&self, provider: &str, context: &str) -> io::Result<()> {
        if self.pm.browse_identity(provider).await.is_ok_and(|id| {
            id.is_some_and(|(p, stamp)| {
                stamp == context
                    && p.plugin_id == INTERNAL_NCM_PLUGIN_ID
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
        }) {
            Ok(())
        } else {
            Err(io::Error::other("NCM provider or account changed"))
        }
    }

    async fn renew_ncm(&self, record: &Record, context: &str) -> io::Result<MediaReader> {
        let b = &record.binding;
        self.check_ncm(&b.provider_id, context).await?;
        let source = self
            .pm
            .resolve_recording(
                INTERNAL_NCM_PLUGIN_ID,
                &b.provider_id,
                &record.dto,
                &b.quality,
                true,
            )
            .await
            .map_err(|_| io::Error::other("could not renew NCM audio grant"))?;
        let RecordingSource::Remote { media, expires_at } = source else {
            return Err(io::Error::other("renewed NCM source is not remote"));
        };
        if expires_at.is_some_and(|expiry| expiry <= super::super::now_epoch_ms()) {
            return Err(io::Error::other("renewed NCM audio grant expired"));
        }
        Ok(media.open().await?.with_range_timeout(PAGE_TIMEOUT))
    }
}
