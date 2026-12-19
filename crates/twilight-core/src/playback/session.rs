use super::*;

/// Reference binding playback session to a SQLite-backed library queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPlaybackQueueReference {
    /// Queue ID in `twilight.sqlite`.
    pub id: String,
    /// Queue revision at snapshot time.
    pub revision: i64,
    /// Active occurrence `entry_id`.
    pub entry_id: String,
    /// 0-based active index.
    pub index: usize,
}

/// Persisted `playback-session.json` v1 envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSessionDocument {
    /// Envelope version (`1`).
    pub version: u8,
    /// ISO-8601 / timestamp string.
    pub saved_at: String,
    /// Active resume policy when saved.
    pub mode: PlaybackResumeMode,
    /// Active play mode.
    pub play_mode: PlaybackOrderMode,
    /// Active track ID.
    pub track_id: String,
    /// Playhead position in seconds.
    pub position: f64,
    /// SQLite queue reference.
    pub library_queue: Option<LibraryPlaybackQueueReference>,
    /// Native-only queue reference when no occurrence is selected (including an undoable clear).
    /// Keep the existing selected-occurrence reference contract intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unselected_queue_id: Option<String>,
    /// Active armed sleep timer if any.
    pub sleep_timer: Option<SleepTimerState>,
}

/// Named saved queue session stored in `queue-workspace.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedQueueSession {
    /// Unique session ID.
    pub id: String,
    /// User-facing session label.
    pub name: String,
    /// Creation timestamp (epoch ms).
    pub created_at_ms: i64,
    /// Update timestamp (epoch ms).
    pub updated_at_ms: i64,
    /// Play mode bound to this session.
    pub play_mode: PlaybackOrderMode,
    /// Playhead position (seconds).
    pub position: f64,
    /// Reference to cloned durable SQLite queue.
    pub library_queue: LibraryPlaybackQueueReference,
}

/// Actual played-track history entry (`MAX_PLAYBACK_ORDER_ENTRIES = 200`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackOrderEntry {
    /// History entry ID.
    pub id: String,
    /// Epoch ms when playback actually started.
    pub played_at_ms: i64,
    /// Track ID.
    pub track_id: String,
    /// Track title snapshot.
    pub title: String,
    /// Track artist snapshot.
    pub artist: String,
    /// Active play mode at start time.
    pub play_mode: PlaybackOrderMode,
}

/// `queue-workspace.json` document persisting up to 20 named queue sessions and 200 played records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWorkspaceDocument {
    /// Schema version (`1`).
    pub version: u8,
    /// Saved named queue sessions (`<= 20`).
    pub sessions: Vec<NamedQueueSession>,
    /// Actual playback order log (`<= 200`).
    pub history: Vec<PlaybackOrderEntry>,
}

impl Default for QueueWorkspaceDocument {
    fn default() -> Self {
        Self {
            version: 1,
            sessions: Vec::new(),
            history: Vec::new(),
        }
    }
}

/// Atomic repository for `playback-session.json` and `queue-workspace.json`.
pub struct PlaybackWorkspacePersistence {
    pub(super) session_path: PathBuf,
    pub(super) workspace_path: PathBuf,
}

impl PlaybackWorkspacePersistence {
    pub(crate) fn import_workspace(&self, db: &TwilightDb) -> CoreResult<()> {
        workspace_service::import_native_workspace(db, self)
    }
    const SESSION_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "playback-session.json",
        max_bytes: MAX_PLAYBACK_JSON_BYTES,
    };
    const WORKSPACE_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "queue-workspace.json",
        max_bytes: MAX_PLAYBACK_JSON_BYTES,
    };

    /// Creates a persistence handle pointing to `session_path` and `workspace_path`.
    pub fn new(session_path: impl AsRef<Path>, workspace_path: impl AsRef<Path>) -> Self {
        Self {
            session_path: session_path.as_ref().to_path_buf(),
            workspace_path: workspace_path.as_ref().to_path_buf(),
        }
    }

    /// Loads `playback-session.json` (recovering `.bak` if corrupt).
    pub fn load_session(&self) -> CoreResult<Option<PlaybackSessionDocument>> {
        match load_json_file_with_backup::<PlaybackSessionDocument, _>(
            &self.session_path,
            Self::SESSION_OPTS,
            |v| {
                v.version == 1
                    && (!v.track_id.is_empty()
                        || v.unselected_queue_id
                            .as_ref()
                            .is_some_and(|id| !id.is_empty()))
            },
        )? {
            JsonFileLoadResult::Missing => Ok(None),
            JsonFileLoadResult::Loaded(s) | JsonFileLoadResult::Recovered { value: s, .. } => {
                Ok(Some(s))
            }
        }
    }

    /// Writes `playback-session.json` atomically.
    pub fn save_session(&self, doc: &PlaybackSessionDocument) -> CoreResult<()> {
        write_json_value_atomic(&self.session_path, doc, Self::SESSION_OPTS, |_| true)?;
        Ok(())
    }

    /// Removes `playback-session.json` and its backup envelope cleanly.
    pub fn clear_session(&self) {
        twilight_media::atomic_json::clear_json_file_artifacts(&self.session_path);
    }

    /// Loads `queue-workspace.json` (or default empty document).
    pub fn load_workspace(&self) -> CoreResult<QueueWorkspaceDocument> {
        let mut doc = match load_json_file_with_backup::<QueueWorkspaceDocument, _>(
            &self.workspace_path,
            Self::WORKSPACE_OPTS,
            |v| v.version == 1,
        )? {
            JsonFileLoadResult::Missing => QueueWorkspaceDocument::default(),
            JsonFileLoadResult::Loaded(w) | JsonFileLoadResult::Recovered { value: w, .. } => w,
        };
        doc.sessions.truncate(MAX_QUEUE_SESSIONS);
        doc.history.truncate(MAX_PLAYBACK_ORDER_ENTRIES);
        Ok(doc)
    }

    /// Persists `queue-workspace.json` atomically enforcing `20` session and `200` history limits.
    pub fn save_workspace(&self, doc: &QueueWorkspaceDocument) -> CoreResult<()> {
        let mut bounded = doc.clone();
        bounded.version = 1;
        bounded.sessions.truncate(MAX_QUEUE_SESSIONS);
        bounded.history.truncate(MAX_PLAYBACK_ORDER_ENTRIES);
        write_json_value_atomic(&self.workspace_path, &bounded, Self::WORKSPACE_OPTS, |_| {
            true
        })?;
        Ok(())
    }
}

impl PlaybackCoordinator {
    /// Saves current playback state & SQLite queue reference according to `PlaybackResumeMode`.
    pub fn save_playback_session(&self, mode: PlaybackResumeMode) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        if mode == PlaybackResumeMode::Off {
            self.persistence.clear_session();
            return Ok(());
        }
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        let Some(w) = win else {
            return Ok(());
        };
        if self.unconfirmed_radio_queue.lock().as_deref()==Some(w.queue.id.as_str()) {return Ok(());}
        let cur = w.current.as_ref();
        let pos = match mode {
            PlaybackResumeMode::TrackAndPosition if cur.is_some() => {
                self.clock.lock().position_at(now_epoch_ms())
            }
            _ => 0.0,
        };
        let doc = PlaybackSessionDocument {
            version: 1,
            saved_at: now_epoch_ms().to_string(),
            mode,
            play_mode: *self.play_mode.read(),
            track_id: cur.map(|entry| entry.track_id.clone()).unwrap_or_default(),
            position: pos,
            library_queue: cur.map(|cur| LibraryPlaybackQueueReference {
                id: w.queue.id.clone(),
                revision: w.queue.revision,
                entry_id: cur.entry_id.clone(),
                index: cur.position,
            }),
            unselected_queue_id: cur.is_none().then_some(w.queue.id),
            sleep_timer: self
                .sleep_timer
                .lock()
                .state()
                .filter(|s| s.active && !s.triggered)
                .cloned(),
        };
        self.persistence.save_session(&doc)
    }

    /// Restores saved session (`track` or `trackAndPosition`) paused at target position.
    pub fn restore_playback_session(
        &self,
        mode: PlaybackResumeMode,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        if mode == PlaybackResumeMode::Off {
            return Ok(None);
        }
        let Some(doc) = self.persistence.load_session()? else {
            return Ok(None);
        };
        if let Some(id) = doc.unselected_queue_id {
            self.bind_queue(&id, doc.play_mode, false, 0.)?;
        } else if let Some(qref) = doc.library_queue {
            // SQLite can advance before the next session checkpoint. Compare the actual
            // bound occurrence, not an index or a revision that also changes on edits.
            self.bind_queue_with_position(&qref.id, doc.play_mode, false, |current| {
                if mode == PlaybackResumeMode::TrackAndPosition
                    && current.entry_id == qref.entry_id
                    && current.track_id == doc.track_id
                {
                    doc.position
                } else {
                    0.
                }
            })?;
        } else {
            return Ok(None);
        }
        self.restore_desktop_timer(doc.sleep_timer, now_epoch_ms());
        Ok(Some(self.snapshot()))
    }
}
