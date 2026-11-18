//! Listening sync coordinator mirroring `src/core/listening/ncmSync.ts`:
//! deduplicates in-flight/completed track scrobbles, enforces 10-second minimum play rules,
//! and isolates provider telemetry faults from playback stability.

use crate::error::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::Mutex;

pub const NCM_SCROBBLE_MIN_PLAYED_SECONDS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmListeningReportInput {
    pub session_key: String,
    pub track_id: String,
    pub source_id: String,
    pub source_type: String,
    pub played_seconds: u64,
    pub duration_seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmListeningReportOutcome {
    pub accepted: bool,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_response: Option<Value>,
}

pub type ReportListeningFn = Arc<
    dyn Fn(NcmListeningReportInput) -> Pin<Box<dyn Future<Output = Result<Value>> + Send>>
        + Send
        + Sync,
>;

/// Coordinates scrobble dispatch for NetEase Cloud Music tracks while preventing duplicate reports.
#[derive(Clone)]
pub struct CoreNcmListeningSync {
    reported_sessions: Arc<Mutex<HashMap<String, u64>>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl Default for CoreNcmListeningSync {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreNcmListeningSync {
    pub fn new() -> Self {
        Self {
            reported_sessions: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub async fn clear_session(&self, session_key: &str) {
        self.reported_sessions.lock().await.remove(session_key);
    }

    /// Evaluates eligibility and submits a single scrobble event for `input` if not yet reported
    /// (or if `played_seconds` increased significantly on an active replay).
    pub async fn submit_if_eligible(
        &self,
        input: NcmListeningReportInput,
        dispatcher: &ReportListeningFn,
    ) -> Result<NcmListeningReportOutcome> {
        if input.track_id.trim().is_empty() {
            return Ok(NcmListeningReportOutcome {
                accepted: false,
                reason: "missing trackId".into(),
                upstream_response: None,
            });
        }
        if input.played_seconds < NCM_SCROBBLE_MIN_PLAYED_SECONDS
            && input.duration_seconds > NCM_SCROBBLE_MIN_PLAYED_SECONDS
        {
            return Ok(NcmListeningReportOutcome {
                accepted: false,
                reason: "played duration below 10s scrobble threshold".into(),
                upstream_response: None,
            });
        }

        {
            let reported = self.reported_sessions.lock().await;
            if let Some(&prev) = reported.get(&input.session_key)
                && input.played_seconds <= prev
            {
                return Ok(NcmListeningReportOutcome {
                    accepted: false,
                    reason: "session already scrobbled".into(),
                    upstream_response: None,
                });
            }
        }

        {
            let mut active = self.in_flight.lock().await;
            if !active.insert(input.session_key.clone()) {
                return Ok(NcmListeningReportOutcome {
                    accepted: false,
                    reason: "scrobble already in flight".into(),
                    upstream_response: None,
                });
            }
        }

        let res = dispatcher(input.clone()).await;
        self.in_flight.lock().await.remove(&input.session_key);

        match res {
            Ok(resp) => {
                self.reported_sessions
                    .lock()
                    .await
                    .insert(input.session_key, input.played_seconds);
                Ok(NcmListeningReportOutcome {
                    accepted: true,
                    reason: "reported".into(),
                    upstream_response: Some(resp),
                })
            }
            Err(err) => Err(err),
        }
    }
}
