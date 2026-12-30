use super::*;

pub(super) struct ScrobbleWatch {
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl ScrobbleWatch {
    pub(super) async fn finish(mut self) {
        let _ = self.stop.send(());
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = self.task.await;
        }
    }
}

/// Live status for NetEase listening history sync (`NcmListeningSyncSetting.vue`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningSyncLiveStatus {
    pub enabled: bool,
    pub available: bool,
    pub last_submitted_title: Option<String>,
    pub last_submitted_seconds: Option<u64>,
    pub last_error: Option<String>,
}

impl TwilightRuntime {
    /// Current live status of NetEase listening sync (`NcmListeningSyncSetting`).
    pub fn ncm_listening_sync_status(&self) -> ListeningSyncLiveStatus {
        let mut s = self.scrobble_status.read().clone();
        s.enabled = self.app.settings().snapshot().ncm_listening_sync_enabled;
        s
    }

    /// Updates `ncm_listening_sync_enabled` in settings and refreshes live sync status.
    pub fn set_ncm_listening_sync_enabled(
        &self,
        enabled: bool,
    ) -> CoreResult<ListeningSyncLiveStatus> {
        self.app
            .update_settings(|s| s.ncm_listening_sync_enabled = enabled)?;
        {
            let mut guard = self.scrobble_status.write();
            guard.enabled = enabled;
            if !enabled {
                guard.last_error = None;
            }
        }
        Ok(self.ncm_listening_sync_status())
    }

    pub(super) fn watch_ncm_listening_sync(&self) {
        let mut slot = self.scrobble_watch.lock();
        if slot.is_some() {
            return;
        }
        let weak = self.weak.clone();
        let (stop, mut stopping) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let mut observer = ncm_listening::Observer::default();
            loop {
                let closing = tokio::select! {
                    _ = &mut stopping => true,
                    _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => false,
                };
                let Some(rt) = weak.upgrade() else { break };
                if let Err(error) = observer
                    .poll(&rt, || rt.app.playback().try_snapshot())
                    .await
                {
                    rt.scrobble_status.write().last_error = Some(error.to_string());
                } else if closing {
                    observer.finish(&rt).await;
                }
                if closing {
                    break;
                }
            }
        });
        *slot = Some(ScrobbleWatch { stop, task });
    }

    pub(super) async fn dispatch_scrobble_report(
        rt: &Arc<Self>,
        account_generation: u64,
        track_id: u64,
        title: &str,
        artist: &str,
        played_seconds: u64,
        duration_seconds: u64,
        ended: bool,
    ) {
        let auth = match rt
            .plugin_manager
            .invoke_account_provider(
                INTERNAL_NCM_PLUGIN_ID,
                "ncm",
                account_generation,
                "checkLogin",
                &[],
            )
            .await
        {
            Ok(auth) => auth,
            Err(error) => {
                rt.scrobble_status.write().last_error = Some(error.to_string());
                return;
            }
        };
        if auth["loggedIn"] != true {
            rt.scrobble_status.write().last_error = Some(
                crate::i18n::pick(
                    rt.app.resolved_locale(),
                    "请先登录网易云音乐，登录后播放的歌曲会自动同步。",
                    "Please sign in to NetEase Cloud Music first; played tracks sync automatically.",
                )
                .into(),
            );
            return;
        }
        let account_id = auth["profile"]["userId"].as_i64().unwrap_or(0);
        if account_id <= 0 {
            return;
        }
        let input = NcmListeningReportInput {
            // A single queue entry can play more than once, including repeat-one.
            session_key: format!("{account_id}:{}:{track_id}", uuid::Uuid::new_v4()),
            track_id: track_id.to_string(),
            source_id: "0".into(),
            source_type: "song".into(),
            played_seconds,
            duration_seconds,
            end_action: Some(if ended { "playend" } else { "interrupt" }.into()),
            bitrate: None,
        };
        match rt
            .report_ncm_listening(input, account_id, title, artist, None)
            .await
        {
            Ok(outcome) if outcome.accepted => {
                let mut g = rt.scrobble_status.write();
                g.last_submitted_title = Some(title.to_owned());
                g.last_submitted_seconds = Some(played_seconds);
                g.last_error = None;
            }
            Ok(_) => {}
            Err(e) => {
                rt.scrobble_status.write().last_error = Some(e.to_string());
            }
        }
    }

    /// Submits an NCM scrobble through [`CoreNcmListeningSync`] (`>= 10s` guard + duplicate session guard),
    /// respecting `settings.ncm_listening_sync_enabled`.
    pub async fn report_ncm_listening(
        &self,
        input: NcmListeningReportInput,
        account_id: i64,
        track_name: &str,
        artist_name: &str,
        level: Option<&str>,
    ) -> CoreResult<NcmListeningReportOutcome> {
        if !self.app.settings().snapshot().ncm_listening_sync_enabled {
            return Ok(NcmListeningReportOutcome {
                accepted: false,
                reason: "ncmListeningSyncEnabled is false".into(),
                upstream_response: None,
            });
        }

        let numeric_song_id = ncm_track_id::parse(&input.track_id).ok_or_else(|| {
            CoreError::InvalidArgument(format!(
                "track_id `{}` is not a valid numeric NCM song id",
                input.track_id
            ))
        })?;

        let pm = Arc::clone(&self.plugin_manager);
        let name_owned = track_name.to_string();
        let artist_owned = artist_name.to_string();
        let level_owned = level.map(ToString::to_string);
        let dispatcher: ReportListeningFn = Arc::new(move |rep: NcmListeningReportInput| {
            let pm = Arc::clone(&pm);
            let name = name_owned.clone();
            let artist = artist_owned.clone();
            let lvl = level_owned.clone();
            Box::pin(async move {
                let mut payload = json!({
                    "id": numeric_song_id,
                    "accountId": account_id,
                    "time": rep.played_seconds,
                    "total": rep.duration_seconds,
                    "name": name,
                    "artist": artist,
                    "sourceid": rep.source_id,
                    "type": rep.source_type,
                });
                if let Some(br) = rep.bitrate {
                    payload["bitrate"] = json!(br);
                }
                if let Some(end) = rep.end_action {
                    payload["end"] = json!(end);
                }
                if let Some(lv) = lvl {
                    payload["level"] = json!(lv);
                }
                pm.invoke_provider(
                    INTERNAL_NCM_PLUGIN_ID,
                    "ncm",
                    "reportListening",
                    &[payload],
                    Some(&rep.session_key),
                )
                .await
            })
        });

        Ok(self
            .ncm_listening_sync
            .submit_if_eligible(input, &dispatcher)
            .await?)
    }
}
