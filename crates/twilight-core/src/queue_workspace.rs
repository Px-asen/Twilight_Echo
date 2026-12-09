use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_db::queue_workspace as store;

#[derive(Debug, Clone, Default)]
pub struct WorkspaceRestoreSources {
    pub providers: HashSet<String>,
    pub network_profiles: HashSet<String>,
    pub streams: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRestoreIssue {
    pub occurrence_id: String,
    pub title: String,
    pub reason: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRestoreResult {
    pub restored: usize,
    pub unavailable: usize,
    pub deferred: usize,
    pub issues: Vec<WorkspaceRestoreIssue>,
}

struct RestoreCandidate {
    db: TwilightDb,
    id: Option<String>,
    adopted: bool,
}
impl Drop for RestoreCandidate {
    fn drop(&mut self) {
        if !self.adopted
            && let Some(id) = &self.id
        {
            let _=self.db.write(|tx|{tx.execute("DELETE FROM queues WHERE id=?1 AND source_kind='session' AND NOT EXISTS(SELECT 1 FROM queue_references WHERE queue_id=?1)",[id])?;Ok(())});
        }
    }
}

fn wire_mode(mode: PlaybackOrderMode) -> &'static str {
    match mode {
        PlaybackOrderMode::Sequential => "sequential",
        PlaybackOrderMode::ListLoop => "listLoop",
        PlaybackOrderMode::Repeat => "repeat",
        PlaybackOrderMode::Shuffle => "shuffle",
        PlaybackOrderMode::Heart => "heart",
    }
}
fn native_mode(mode: &str) -> CoreResult<PlaybackOrderMode> {
    native_mode_for(mode, crate::i18n::AppLocale::ZhCn)
}
fn native_mode_for(mode: &str, locale: crate::i18n::AppLocale) -> CoreResult<PlaybackOrderMode> {
    match mode {
        "sequential" => Ok(PlaybackOrderMode::Sequential),
        "listLoop" => Ok(PlaybackOrderMode::ListLoop),
        "repeat" => Ok(PlaybackOrderMode::Repeat),
        "shuffle" => Ok(PlaybackOrderMode::Shuffle),
        "heart" => Ok(PlaybackOrderMode::Heart),
        _ => Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "会话播放模式无效",
            "Invalid session play mode",
        ))),
    }
}
fn epoch(db: &TwilightDb, stamp: &str) -> i64 {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT CAST(round((julianday(?1)-2440587.5)*86400000) AS INTEGER)",
            [stamp],
            |r| r.get(0),
        )?)
    })
    .unwrap_or(0)
}

fn entry_track(db: &TwilightDb, entry: &QueueEntryView) -> CoreResult<Value> {
    let raw = entry
        .snapshot_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let mut value = if let Some(raw) = raw {
        raw
    } else if let Some(t) = &entry.track {
        let raw: Option<String> = db.read(|conn| {
            Ok(conn
                .query_row(
                    "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
                    [&t.id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten())
        })?;
        let mut value = raw
            .map(|raw| serde_json::from_str::<Value>(&raw))
            .transpose()?
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        for (key, value_part) in [
            ("id", json!(t.id)),
            ("source", json!(t.source)),
            ("title", json!(t.title)),
            ("artist", json!(t.artist)),
            ("album", json!(t.album)),
            ("duration", json!(t.duration)),
            ("filePath", json!(t.portable_path)),
        ] {
            value[key] = value_part;
        }
        if let Some(start) = t.cue_start_sec {
            if !value["cueRange"].is_object() {
                value["cueRange"] = json!({});
            }
            value["cueRange"]["startSeconds"] = start.into();
            value["cueRange"]["endSeconds"] = t
                .cue_end_sec
                .or_else(|| (t.duration > 0.).then_some(start + t.duration))
                .into();
        }
        if let Some(index) = t.sacd_iso_track {
            value["sacdSource"] = format!("{}?area=2ch&track={index}", t.portable_path).into();
        }
        value
    } else {
        json!({"id":entry.track_id,"source":"local","title":entry.track_id,"artist":"","album":"","duration":0.})
    };
    value["queueEntryId"] = entry.entry_id.clone().into();
    Ok(value)
}

fn saved_track(db: &TwilightDb, entry: &QueueEntryView) -> CoreResult<Value> {
    let value = entry_track(db, entry)?;
    let source = value["source"]
        .as_str()
        .filter(|s| !s.contains(['/', ':', '\\']))
        .unwrap_or_else(|| {
            if value["radioStationId"].is_string() {
                "radio"
            } else if value["podcastEpisodeId"].is_string() {
                "podcast"
            } else if value["networkEntryId"].is_string() {
                "network"
            } else {
                "local"
            }
        });
    let mut saved = json!({"id":entry.track_id,"queueEntryId":entry.entry_id,"source":source,
        "title":value["title"].as_str().unwrap_or(&entry.track_id),"artist":value["artist"].as_str().unwrap_or(""),
        "album":value["album"].as_str().unwrap_or(""),"duration":value["duration"].as_f64().filter(|v|v.is_finite()&&*v>=0.).unwrap_or(0.)});
    if value["sourceSelection"] == "explicit" {
        saved["sourceSelection"] = "explicit".into();
    }
    if source == "local" {
        if let Some(path) = value["filePath"]
            .as_str()
            .filter(|p| !p.is_empty())
            .or_else(|| value["source"].as_str().filter(|s| s.contains(['/', '\\'])))
        {
            // Native Windows scans may retain the verbatim prefix. The portable
            // session contract accepts drive/UNC paths and keeps the original track ID.
            let portable = path.replace('\\', "/");
            let path = if let Some(unc) = portable.strip_prefix("//?/UNC/") {
                format!("//{unc}")
            } else {
                portable.strip_prefix("//?/").unwrap_or(&portable).to_owned()
            };
            saved["filePath"] = path.into();
        }
        for key in ["subTrack", "cueRange"] {
            if let Some(value) = value.get(key) {
                saved[key] = value.clone();
            }
        }
    }
    if value["ncmSongId"].as_i64().is_some_and(|id| id > 0) {
        saved["ncmSongId"] = value["ncmSongId"].clone();
    }
    if source == "network" {
        if let Some(network) = value.get("network") {
            saved["network"] = network.clone();
        } else if let Some(n) = value.get("networkSource") {
            saved["network"] = json!({"profileId":n["profileId"],"entryId":n["entry"]["id"],"path":n["entry"]["path"].as_str().or_else(||n["entry"]["remotePath"].as_str()),"name":n["entry"]["name"]});
        }
    }
    Ok(saved)
}

pub(super) fn import_native_workspace(
    db: &TwilightDb,
    persistence: &PlaybackWorkspacePersistence,
) -> CoreResult<()> {
    import_native_workspace_for(db, persistence, crate::i18n::AppLocale::ZhCn)
}

pub(super) fn import_native_workspace_for(
    db: &TwilightDb,
    persistence: &PlaybackWorkspacePersistence,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    if !persistence.workspace_path.exists() {
        return Ok(());
    }
    if std::fs::metadata(&persistence.workspace_path)?.len() > 32 * 1024 * 1024 {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "会话文件超过 32 MiB",
            "Workspace session file exceeds 32 MiB",
        )));
    }
    let raw = std::fs::read_to_string(&persistence.workspace_path)?;
    let origin = format!(
        "native:{}",
        persistence
            .workspace_path
            .canonicalize()?
            .to_string_lossy()
            .replace('\\', "/")
            .to_lowercase()
    );
    if store::import_receipt_unchanged(db, &origin, &raw)? {
        return Ok(());
    }
    let value: Value = serde_json::from_str(&raw)?;
    let converted = if value["sessions"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s.get("createdAtMs").is_some()))
        || value["history"]
            .as_array()
            .is_some_and(|a| a.iter().any(|s| s.get("playedAtMs").is_some()))
    {
        let old: QueueWorkspaceDocument = serde_json::from_value(value)?;
        let mut document = store::Document::default();
        for session in old.sessions {
            document.sessions.push(store::Session {
                id: session.id,
                name: session.name,
                created_at: db.read(|c| store::iso_timestamp(c, session.created_at_ms))?,
                updated_at: db.read(|c| store::iso_timestamp(c, session.updated_at_ms))?,
                play_mode: wire_mode(if session.play_mode == PlaybackOrderMode::Heart {
                    PlaybackOrderMode::Sequential
                } else {
                    session.play_mode
                })
                .into(),
                entries: Vec::new(),
                original_entry_ids: Vec::new(),
                current_entry_id: Some(session.library_queue.entry_id.clone()),
                position: session.position,
                library_queue: Some(store::QueueReference {
                    id: session.library_queue.id,
                    revision: session.library_queue.revision,
                    entry_id: session.library_queue.entry_id,
                    index: session.library_queue.index,
                }),
                extra: Default::default(),
            });
        }
        // Earlier native history is newest first; the source document is chronological.
        for item in old.history.into_iter().rev() {
            let track = twilight_db::library::get_track_by_id(db, &item.track_id)?;
            let mut saved = saved_track(
                db,
                &QueueEntryView {
                    entry_id: format!("legacy:{}", item.id),
                    position: 0,
                    original_position: 0,
                    track_id: item.track_id,
                    snapshot_json: None,
                    track,
                },
            )?;
            saved["title"] = item.title.into();
            saved["artist"] = item.artist.into();
            document.history.push(store::HistoryEntry {
                id: item.id,
                played_at: db.read(|c| store::iso_timestamp(c, item.played_at_ms))?,
                track: saved,
                play_mode: wire_mode(item.play_mode).into(),
                extra: Default::default(),
            });
        }
        serde_json::to_string(&document)?
    } else {
        raw.clone()
    };
    store::import_document_with_receipt(db, &origin, &converted, &raw, now_epoch_ms())?;
    Ok(())
}

impl PlaybackCoordinator {
    pub fn workspace_revision(&self) -> CoreResult<i64> {
        if let Some(error) = self.workspace_import_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        if let Some(error) = self.workspace_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        Ok(self.db.read(|c|Ok(c.query_row("SELECT COALESCE((SELECT revision FROM app_kv_domains WHERE domain='queue_workspace'),0)",[],|r|r.get(0))?))?)
    }
    pub fn workspace_snapshot(&self) -> CoreResult<store::Snapshot> {
        if let Some(error) = self.workspace_import_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        let result = store::read(&self.db)?;
        if let Some(error) = self.workspace_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        Ok(result)
    }
    pub fn reload_workspace(&self) -> CoreResult<store::Snapshot> {
        if let Err(error) = import_native_workspace(&self.db, &self.persistence) {
            *self.workspace_import_error.lock() = Some(error.to_string());
            return Err(error);
        }
        *self.workspace_import_error.lock() = None;
        self.flush_workspace_history()?;
        let result = store::read(&self.db)?;
        *self.workspace_error.lock() = None;
        Ok(result)
    }
    pub fn flush_workspace_history(&self) -> CoreResult<()> {
        let mut pending = self.pending_history.lock();
        if pending.is_empty() {
            return Ok(());
        }
        if let Some(error) = self.workspace_import_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        let had_pending = !pending.is_empty();
        while let Some(entry) = pending.first().cloned() {
            match store::append_history(&self.db, entry, now_epoch_ms()) {
                Ok(_) => {
                    pending.remove(0);
                }
                Err(error) => {
                    *self.workspace_error.lock() = Some(error.to_string());
                    return Err(error.into());
                }
            }
        }
        if had_pending {
            *self.workspace_error.lock() = None;
        }
        Ok(())
    }
    pub fn edit_workspace(&self, expected: i64, edit: store::Edit) -> CoreResult<store::Snapshot> {
        if let Some(error) = self.workspace_import_error.lock().as_ref() {
            return Err(CoreError::Conflict(error.clone()));
        }
        Ok(store::edit(&self.db, expected, edit, now_epoch_ms())?)
    }
    pub fn save_workspace_session(
        &self,
        expected: i64,
        name: String,
        id: Option<String>,
    ) -> CoreResult<store::Snapshot> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let window = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "队列为空，无法保存会话",
                        "Queue is empty; cannot save session",
                    )
                    .into(),
                )
            })?;
        let current = window.current.ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "队列为空，无法保存会话",
                    "Queue is empty; cannot save session",
                )
                .into(),
            )
        })?;
        self.edit_workspace(
            expected,
            store::Edit::Save {
                id,
                name,
                reference: store::QueueReference {
                    id: window.queue.id,
                    revision: window.queue.revision,
                    entry_id: current.entry_id,
                    index: current.position,
                },
                position: self.clock.lock().position_at(now_epoch_ms()),
                play_mode: wire_mode(*self.play_mode.read()).into(),
            },
        )
    }
    /// Existing native caller contract captures an independent queue; UI uses shared source references.
    pub fn save_named_queue_session(&self, name: &str) -> CoreResult<NamedQueueSession> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let window = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(crate::i18n::pick(locale, "队列为空", "Queue is empty").into())
            })?;
        let current = window.current.ok_or_else(|| {
            CoreError::NotFound(crate::i18n::pick(locale, "队列为空", "Queue is empty").into())
        })?;
        let cloned = clone_library_queue(&self.db, &window.queue.id, None)?;
        let expected = store::read(&self.db)?.revision;
        let snapshot = self.edit_workspace(
            expected,
            store::Edit::Save {
                id: None,
                name: name.into(),
                reference: store::QueueReference {
                    id: cloned.id,
                    revision: cloned.revision,
                    entry_id: current.entry_id,
                    index: current.position,
                },
                position: self.clock.lock().position_at(now_epoch_ms()),
                play_mode: wire_mode(*self.play_mode.read()).into(),
            },
        )?;
        Ok(self
            .compat_session(snapshot.data.sessions.last().unwrap())
            .unwrap())
    }
    fn compat_session(&self, session: &store::Session) -> Option<NamedQueueSession> {
        let reference = session.library_queue.as_ref()?;
        Some(NamedQueueSession {
            id: session.id.clone(),
            name: session.name.clone(),
            created_at_ms: epoch(&self.db, &session.created_at),
            updated_at_ms: epoch(&self.db, &session.updated_at),
            play_mode: native_mode(&session.play_mode).ok()?,
            position: session.position,
            library_queue: LibraryPlaybackQueueReference {
                id: reference.id.clone(),
                revision: reference.revision,
                entry_id: reference.entry_id.clone(),
                index: reference.index,
            },
        })
    }
    pub fn named_queue_sessions(&self) -> Vec<NamedQueueSession> {
        match store::read(&self.db) {
            Ok(doc) => doc
                .data
                .sessions
                .iter()
                .filter_map(|s| self.compat_session(s))
                .collect(),
            Err(error) => {
                *self.workspace_error.lock() = Some(error.to_string());
                Vec::new()
            }
        }
    }
    pub fn playback_order_history(&self) -> Vec<PlaybackOrderEntry> {
        match store::read(&self.db) {
            Ok(doc) => doc
                .data
                .history
                .into_iter()
                .rev()
                .filter_map(|entry| {
                    Some(PlaybackOrderEntry {
                        id: entry.id,
                        played_at_ms: epoch(&self.db, &entry.played_at),
                        track_id: entry.track["id"].as_str()?.into(),
                        title: entry.track["title"].as_str()?.into(),
                        artist: entry.track["artist"].as_str()?.into(),
                        play_mode: native_mode(&entry.play_mode).ok()?,
                    })
                })
                .collect(),
            Err(error) => {
                *self.workspace_error.lock() = Some(error.to_string());
                Vec::new()
            }
        }
    }
    pub(super) fn record_played_entry(
        &self,
        entry: &QueueEntryView,
        mode: PlaybackOrderMode,
        now: i64,
    ) {
        if self.clock.lock().snapshot().state != PlaybackTransportState::Playing {
            return;
        }
        if let Some(native) = self.native.get()
            && !native
                .engine
                .playback_info()
                .is_ok_and(|info| info.state == PlaybackState::Playing)
        {
            return;
        }
        let identity = format!("{}\0{}", entry.entry_id, entry.track_id);
        if self.last_played_entry.lock().as_ref() == Some(&identity) {
            return;
        }
        let stamp = match self.db.read(|c| store::iso_timestamp(c, now)) {
            Ok(s) => s,
            Err(e) => {
                *self.workspace_error.lock() = Some(e.to_string());
                return;
            }
        };
        let track = match saved_track(&self.db, entry) {
            Ok(track) => track,
            Err(e) => {
                *self.workspace_error.lock() = Some(e.to_string());
                return;
            }
        };
        let history = store::HistoryEntry {
            id: Uuid::new_v4().to_string(),
            played_at: stamp,
            track,
            play_mode: wire_mode(mode).into(),
            extra: Default::default(),
        };
        *self.last_played_entry.lock() = Some(identity);
        let mut pending = self.pending_history.lock();
        pending.push(history);
        if pending.len() > MAX_PLAYBACK_ORDER_ENTRIES {
            pending.remove(0);
        }
        drop(pending);
        let _ = self.flush_workspace_history();
    }
    pub fn restore_workspace_session(
        &self,
        expected: i64,
        id: &str,
        play: bool,
        cancel: &AtomicBool,
        sources: &WorkspaceRestoreSources,
    ) -> CoreResult<WorkspaceRestoreResult> {
        let locale = self.resolved_locale();
        let initial = self
            .snapshot()
            .window
            .map(|w| (w.queue.id, w.queue.revision, w.queue.selected_entry_id));
        let doc = self.workspace_snapshot()?;
        if doc.revision != expected {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "会话已变化，请刷新后重试",
                    "Session changed; refresh and retry",
                )
                .into(),
            ));
        }
        let session = doc
            .data
            .sessions
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "此会话已删除", "This session has been deleted")
                        .into(),
                )
            })?
            .clone();
        let guard = || -> CoreResult<()> {
            if cancel.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "已取消恢复会话", "Session restore cancelled")
                        .into(),
                ));
            }
            if store::read(&self.db)?.data.sessions != doc.data.sessions {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "会话已变化，请重新选择",
                        "Session changed; please select again",
                    )
                    .into(),
                ));
            }
            Ok(())
        };
        guard()?;
        let mode = native_mode_for(&session.play_mode, locale)?;
        let mut outcome = WorkspaceRestoreResult::default();
        let (queue_id, position) = if let Some(reference) = &session.library_queue {
            let queue = twilight_db::queue::get_queue_snapshot(&self.db, &reference.id)?;
            if queue.total == 0 {
                return Err(CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "数据库队列已删除或没有可用资源，当前队列未改变",
                        "Database queue was deleted or has no available tracks; current queue is unchanged",
                    )
                    .into(),
                ));
            }
            outcome.restored = queue.total;
            guard()?;
            (queue.id, session.position)
        } else {
            let mut entries = Vec::new();
            let mut tracks = Vec::new();
            let mut selected = None;
            let mut local_cache = HashMap::new();
            let mut authorized = HashMap::new();
            let mut fenced = HashSet::new();
            for (i, saved) in session.entries.iter().enumerate() {
                if i % 200 == 0 {
                    guard()?;
                }
                let source = saved["source"].as_str().unwrap();
                let track_id = saved["id"].as_str().unwrap();
                let mut reason = None;
                let snapshot = match source {
                    "local" => match {
                        if !local_cache.contains_key(track_id) {
                            local_cache.insert(
                                track_id.to_string(),
                                twilight_db::library::get_track_by_id(&self.db, track_id)?,
                            );
                        }
                        local_cache[track_id].clone()
                    } {
                        Some(track)
                            if *authorized
                                .entry(track.portable_path.clone())
                                .or_insert_with(|| Path::new(&track.portable_path).is_file()) =>
                        {
                            let entry = QueueEntryView {
                                entry_id: saved["queueEntryId"].as_str().unwrap().into(),
                                position: i,
                                original_position: i,
                                track_id: track.id.clone(),
                                snapshot_json: None,
                                track: Some(track.clone()),
                            };
                            let mut value = entry_track(&self.db, &entry)?;
                            let native = build_tae_queue_item(&self.db, &entry);
                            if let Some(tags) = native.replay_gain {
                                if let Some(tags) = serde_json::to_value(tags)?.as_object() {
                                    for (key, item) in tags {
                                        value[key] = item.clone();
                                    }
                                }
                            }
                            if let Some(sub_track) = native.sub_track {
                                value["subTrack"] = sub_track.into();
                            }
                            value["playlistSourceSnapshot"] = true.into();
                            if fenced.insert(track.id.clone()) {
                                tracks.push(track);
                            }
                            Some(value)
                        }
                        Some(_) => {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "本地文件缺失或未获授权",
                                "Local file missing or unauthorized",
                            ));
                            None
                        }
                        None => {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "曲目已不在本地库中",
                                "Track is no longer in local library",
                            ));
                            None
                        }
                    },
                    "radio" | "podcast" => sources
                        .streams
                        .get(&format!("{source}:{track_id}"))
                        .cloned()
                        .or_else(|| {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "电台或播客条目已移除",
                                "Radio or podcast item was removed",
                            ));
                            None
                        }),
                    "network" => {
                        if !saved["network"].is_object() {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "缺少网络来源身份，请从网络源重新加入",
                                "Missing network source identity; re-add from network source",
                            ));
                            None
                        } else if !sources
                            .network_profiles
                            .contains(saved["network"]["profileId"].as_str().unwrap())
                        {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "网络源已移除",
                                "Network source removed",
                            ));
                            None
                        } else {
                            outcome.deferred += 1;
                            Some(saved.clone())
                        }
                    }
                    _ => {
                        if sources.providers.contains(source) {
                            outcome.deferred += 1;
                            Some(saved.clone())
                        } else {
                            reason = Some(crate::i18n::pick(
                                locale,
                                "音源未安装、未启用或不可用",
                                "Music source is not installed, enabled, or available",
                            ));
                            None
                        }
                    }
                };
                if let Some(mut snapshot) = snapshot {
                    if saved["sourceSelection"] == "explicit" {
                        snapshot["sourceSelection"] = "explicit".into();
                    }
                    let entry_id = saved["queueEntryId"].as_str().unwrap().to_string();
                    if session.current_entry_id.as_ref() == Some(&entry_id) {
                        selected = Some(entries.len());
                    }
                    entries.push(store::RestoredEntry {
                        entry_id,
                        track_id: track_id.into(),
                        original_position: 0,
                        snapshot,
                    });
                } else {
                    outcome.unavailable += 1;
                    if outcome.issues.len() < 200 {
                        outcome.issues.push(WorkspaceRestoreIssue {
                            occurrence_id: saved["queueEntryId"].as_str().unwrap().into(),
                            title: saved["title"].as_str().unwrap().into(),
                            reason: reason
                                .unwrap_or_else(|| {
                                    crate::i18n::pick(locale, "资源不可用", "Resource unavailable")
                                })
                                .into(),
                        });
                    }
                }
            }
            if entries.is_empty() {
                return Err(CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "会话中的资源均不可用，当前队列未改变",
                        "None of the session tracks are available; current queue is unchanged",
                    )
                    .into(),
                ));
            }
            let positions = entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.entry_id.clone(), i))
                .collect::<HashMap<_, _>>();
            let mut original = 0;
            for id in &session.original_entry_ids {
                if let Some(index) = positions.get(id) {
                    entries[*index].original_position = original;
                    original += 1;
                }
            }
            guard()?;
            let id = store::publish_restored_queue(
                &self.db,
                &session,
                &doc.data.sessions,
                &entries,
                selected.unwrap_or(0),
                &tracks,
                || cancel.load(Ordering::Acquire),
            )?;
            outcome.restored = entries.len();
            (
                id,
                if selected.is_some() {
                    session.position
                } else {
                    0.
                },
            )
        };
        let mut candidate = RestoreCandidate {
            db: self.db.clone(),
            id: session.library_queue.is_none().then(|| queue_id.clone()),
            adopted: false,
        };
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        guard()?;
        if self
            .snapshot()
            .window
            .map(|w| (w.queue.id, w.queue.revision, w.queue.selected_entry_id))
            != initial
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "队列选中项已变化，已取消恢复",
                    "Selected queue item changed; restore cancelled",
                )
                .into(),
            ));
        }
        if session.library_queue.is_some() {
            let queue = twilight_db::queue::get_queue_snapshot(&self.db, &queue_id)?;
            edit_library_queue(
                &self.db,
                &queue_id,
                queue.revision,
                LibraryQueueEdit::Mode {
                    play_mode: Some(to_queue_play_mode(mode)),
                    order: if mode == PlaybackOrderMode::Shuffle {
                        QueueOrder::Shuffle
                    } else {
                        QueueOrder::Original
                    },
                },
            )?;
        }
        guard()?;
        let maint = LibraryNativeQueueMaintainer::bind(&self.db, &queue_id)?;
        let win = maint.current_window().cloned().unwrap();
        let current = win.current.as_ref().ok_or_else(|| {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "会话当前歌曲不可用",
                    "Session's current track is unavailable",
                )
                .into(),
            )
        })?;
        self.stop()?;
        candidate.adopted = true;
        *self.maintainer.lock() = Some(maint);
        *self.native_window.lock() = None;
        *self.play_mode.write() = mode;
        self.clock.lock().begin(
            PlaybackClockTransition {
                track_id: current.track_id.clone(),
                position,
                duration: Some(entry_duration_seconds(current)),
                rate: Some(1.),
                state: Some(PlaybackTransportState::Paused),
            },
            now_epoch_ms(),
        );
        self.save_playback_session(PlaybackResumeMode::TrackAndPosition)?;
        if play {
            guard()?;
            self.play()?;
        }
        Ok(outcome)
    }
}
