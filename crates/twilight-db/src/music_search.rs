//! Revision-fenced database pages for the unified song search contract.
//! Rank lightweight metadata; hydrate full track/source records only for the requested page.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{TrackRecord, get_browse_revision_conn, get_track_by_id_conn},
    logical_tracks::{RecordingVersion, Versions, id_order, title_order},
    search_relevance::{Fields, Query, Signals, score},
    search_spelling::{Index, tolerance},
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionStamp {
    pub revision: i64,
    payload: Option<String>,
}

/// Inputs that change the effective recording favorite. Retain the version payload because
/// imported documents may replace it without increasing the stored revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavoriteStamp {
    revisions: [i64; 5],
    versions: Option<(i64, std::sync::Arc<str>)>,
}

pub fn favorite_stamp(db: &TwilightDb, previous: Option<&FavoriteStamp>) -> DbResult<FavoriteStamp> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let mut revisions = [0; 5];
        for (index, domain) in ["library", "metadata", "catalog", "preferences", "playlists"].iter().enumerate() {
            revisions[index] = get_browse_revision_conn(&tx, domain)?;
        }
        let prior_version = previous.and_then(|stamp| stamp.versions.as_ref());
        // Compare in SQLite without copying a possibly large version document every frame.
        let version = tx.query_row(
            "SELECT revision,payload_json IS ?1 FROM app_kv_domains WHERE domain='core:versions'",
            [prior_version.map(|(_, value)| value.as_ref())],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)),
        ).optional()?;
        let versions = match version {
            None => None,
            Some((revision, true)) => Some((revision, prior_version.unwrap().1.clone())),
            Some((revision, false)) => {
                let raw: String = tx.query_row("SELECT payload_json FROM app_kv_domains WHERE domain='core:versions'", [], |row| row.get(0))?;
                Some((revision, std::sync::Arc::from(raw)))
            }
        };
        tx.commit()?;
        Ok(FavoriteStamp { revisions, versions })
    })
}
#[derive(Debug, Clone)]
pub struct Page {
    pub library_revision: i64,
    pub version_stamp: VersionStamp,
    pub versions: Versions,
    pub items: Vec<(TrackRecord, Value)>,
    pub total: usize,
    pub has_more: bool,
    /// Complete authoritative local order; result snapshots hydrate only their visible page.
    pub local_query_ids: Option<Vec<String>>,
}
pub fn read_versions(conn: &Connection) -> DbResult<(VersionStamp, Versions)> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT revision,payload_json FROM app_kv_domains WHERE domain='core:versions'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let stamp = VersionStamp {
        revision: row.as_ref().map_or(0, |r| r.0),
        payload: row.map(|r| r.1),
    };
    let Some(raw) = stamp.payload.as_deref() else {
        return Ok((stamp, Versions::default()));
    };
    let graph = crate::version_rules::Graph::from_rows(raw)?;
    let tracks = graph
        .tracks
        .versions
        .into_iter()
        .map(|v| RecordingVersion {
            id: v.id,
            sources: v.sources,
            preferred_source: v.preferred_source,
        })
        .collect();
    Ok((stamp, Versions::new(tracks)))
}
pub fn confirm(db: &TwilightDb, library_revision: i64, stamp: &VersionStamp) -> DbResult<()> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let current = get_browse_revision_conn(&tx, "library")?;
        if current != library_revision {
            return Err(DbError::StaleRevision {
                expected: library_revision,
                actual: current,
            });
        }
        let actual = read_versions(&tx)?.0;
        if actual != *stamp {
            return Err(DbError::invalid_arg("音源或版本偏好已变化，请重新搜索"));
        }
        tx.commit()?;
        Ok(())
    })
}
pub fn append_to_queue(
    db: &TwilightDb,
    queue: &crate::queue::LibraryQueueSnapshot,
    page_revision: i64,
    stamp: &VersionStamp,
    item: &crate::queue::QueueInsertItem,
    track: Option<&TrackRecord>,
) -> DbResult<()> {
    crate::queue::edit_library_queue_guarded(
        db,
        &queue.id,
        queue.revision,
        crate::queue::LibraryQueueEdit::Insert {
            items: vec![item.clone()],
            before_entry_id: None,
            after_entry_id: None,
            preserve_duplicates: true,
            is_extension: false,
        },
        track.map(std::slice::from_ref).unwrap_or(&[]),
        |tx| {
            let current = get_browse_revision_conn(tx, "library")?;
            if current != page_revision {
                return Err(DbError::StaleRevision {
                    expected: page_revision,
                    actual: current,
                });
            }
            if read_versions(tx)?.0 != *stamp {
                return Err(DbError::invalid_arg("版本偏好已变化，请重新搜索"));
            }
            Ok(())
        },
    )?;
    Ok(())
}
pub fn create_playback_queue(
    db: &TwilightDb,
    library_revision: i64,
    stamp: &VersionStamp,
    item: &crate::queue::QueueInsertItem,
    track: Option<&TrackRecord>,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    create_search_queue(
        db,
        library_revision,
        stamp,
        std::slice::from_ref(item),
        0,
        track,
        None,
    )
}

/// Binds the displayed selection to the order of its authoritative database query.
pub fn create_search_queue(
    db: &TwilightDb,
    library_revision: i64,
    stamp: &VersionStamp,
    items: &[crate::queue::QueueInsertItem],
    selected: usize,
    track: Option<&TrackRecord>,
    cancel: Option<&AtomicBool>,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    create_search_queue_in_mode(
        db,
        library_revision,
        stamp,
        items,
        selected,
        track,
        cancel,
        crate::queue::QueuePlayMode::Sequential,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn create_search_queue_in_mode(
    db: &TwilightDb,
    library_revision: i64,
    stamp: &VersionStamp,
    items: &[crate::queue::QueueInsertItem],
    selected: usize,
    track: Option<&TrackRecord>,
    cancel: Option<&AtomicBool>,
    mode: crate::queue::QueuePlayMode,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    create_search_queue_for_order(
        db,
        library_revision,
        stamp,
        items,
        selected,
        track,
        cancel,
        mode,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn create_search_queue_for_order(
    db: &TwilightDb,
    library_revision: i64,
    stamp: &VersionStamp,
    items: &[crate::queue::QueueInsertItem],
    selected: usize,
    track: Option<&TrackRecord>,
    cancel: Option<&AtomicBool>,
    mode: crate::queue::QueuePlayMode,
    history_revision: Option<i64>,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    if selected >= items.len() {
        return Err(DbError::invalid_arg("搜索结果中没有选中的歌曲"));
    }
    db.write(|tx| {
        cancelled(cancel)?;
        if let Some(expected) = history_revision {
            let actual = get_browse_revision_conn(tx, "albumHistory")?;
            if actual != expected {
                return Err(DbError::StaleRevision { expected, actual });
            }
        }
        let current = get_browse_revision_conn(tx, "library")?;
        if current != library_revision {
            return Err(DbError::StaleRevision {
                expected: library_revision,
                actual: current,
            });
        }
        if read_versions(tx)?.0 != *stamp {
            return Err(DbError::invalid_arg("版本偏好已变化，请重新搜索"));
        }
        if let Some(track) = track {
            crate::library::validate_track_fences(tx, std::slice::from_ref(track))?;
        }
        let queue = crate::queue::create_queue_tx(
            tx,
            None,
            items,
            if mode == crate::queue::QueuePlayMode::Shuffle {
                crate::queue::QueueOrder::Shuffle
            } else {
                crate::queue::QueueOrder::Original
            },
            Some(mode),
            Some(selected),
            "search",
            None,
        )?;
        cancelled(cancel)?;
        Ok(queue)
    })
}
fn cancelled(cancel: Option<&AtomicBool>) -> DbResult<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        Err(DbError::invalid_arg("搜索已取消"))
    } else {
        Ok(())
    }
}

/// Candidate buckets are deliberately broader than recording equivalence: the final test
/// still checks source variants, provider identity, version hints and duration via can_share.
#[derive(Hash, PartialEq, Eq)]
enum FavoriteBucket {
    Id(String),
    Source(String),
    Version(String),
    Logical(String),
}

impl FavoriteBucket {
    fn for_track(track: &Value, versions: &Versions) -> DbResult<[Self; 3]> {
        let field = |key: &str| track[key].as_str().unwrap_or("");
        let id = field("id");
        Ok([
            Self::Id(id.into()),
            Self::Source(crate::playlist_migration::source_key(track)?),
            match versions.version(track)? {
                Some(v) => Self::Version(v.id.clone()),
                None => Self::Logical(crate::identity::get_logical_track_key(
                    id,
                    field("title"),
                    field("artist"),
                )),
            },
        ])
    }
}

#[derive(Default)]
struct FavoriteIndex {
    // Append-only slot ordinals preserve the previous comparison order, including on errors.
    slots: Vec<Option<(String, Value)>>,
    buckets: HashMap<FavoriteBucket, Vec<usize>>,
    unkeyed: Vec<usize>,
}

impl FavoriteIndex {
    fn from_members(members: Vec<(String, Value)>, versions: &Versions) -> Self {
        let mut index = Self::default();
        for (entry, member) in members {
            index.insert(entry, member, versions);
        }
        index
    }

    fn insert(&mut self, entry: String, member: Value, versions: &Versions) {
        let i = self.slots.len();
        if let Ok(keys) = FavoriteBucket::for_track(&member, versions) {
            for key in keys {
                self.buckets.entry(key).or_default().push(i);
            }
        } else {
            // Retained legacy payloads without an ID must reach the ordinary validator if
            // membership comparison actually needs them; an explicit preference needn't read them.
            self.unkeyed.push(i);
        }
        self.slots.push(Some((entry, member)));
    }

    fn candidates(&self, track: &Value, versions: &Versions) -> DbResult<Vec<usize>> {
        let mut slots = self.unkeyed.clone();
        for key in FavoriteBucket::for_track(track, versions)? {
            if let Some(bucket) = self.buckets.get(&key) {
                slots.extend_from_slice(bucket);
            }
        }
        slots.sort_unstable();
        slots.dedup();
        slots.retain(|i| self.slots[*i].is_some());
        Ok(slots)
    }
}

/// Explicit application favorites retain remote snapshots so restart can recover their source.
pub fn set_favorites(
    db: &TwilightDb,
    tracks: &[Value],
    library_revision: i64,
    stamp: &VersionStamp,
    favorite: bool,
    cancel: &AtomicBool,
) -> DbResult<()> {
    db.write(|tx| {
        set_favorites_tx(
            tx,
            tracks.iter().map(Ok),
            library_revision,
            stamp,
            favorite,
            cancel,
        )
    })
}

pub(crate) fn set_favorites_tx<T: std::borrow::Borrow<Value>>(
    tx: &rusqlite::Transaction<'_>,
    tracks: impl Iterator<Item = DbResult<T>>,
    library_revision: i64,
    stamp: &VersionStamp,
    favorite: bool,
    cancel: &AtomicBool,
) -> DbResult<()> {
    cancelled(Some(cancel))?;
    let current = get_browse_revision_conn(tx, "library")?;
    if current != library_revision {
        return Err(DbError::StaleRevision {
            expected: library_revision,
            actual: current,
        });
    }
    if read_versions(tx)?.0 != *stamp {
        return Err(DbError::invalid_arg("版本偏好已变化，请重新搜索"));
    }
    let playlist: String = tx.query_row(
        "SELECT id FROM playlists WHERE is_favorites_backing=1 LIMIT 1",
        [],
        |r| r.get(0),
    )?;
    let now = crate::library::now_epoch_ms();
    let before = favorite_members(tx)?;
    let mut old_keys = HashSet::new();
    for (_, member) in &before {
        if let Some(key) = favorite_key(tx, member, false)? {
            old_keys.insert(key);
        }
    }
    let (_, versions) = read_versions(tx)?;
    let mut changed = false;
    let mut existing = FavoriteIndex::from_members(before, &versions);
    for track in tracks {
        let value = track?;
        let track = value.borrow();
        cancelled(Some(cancel))?;
        let source_key = crate::playlist_migration::source_key(track)?;
        let id = track["id"]
            .as_str()
            .ok_or_else(|| DbError::invalid_arg("歌曲身份无效"))?;
        let source = track["source"].as_str().unwrap_or("local");
        if source == "local" {
            let current = get_track_by_id_conn(tx, id)?
                .ok_or_else(|| DbError::NotFound("歌曲已移除".into()))?;
            if crate::playlist_migration::source_key(&track_data(tx, &current)?)? != source_key {
                return Err(DbError::invalid_arg("歌曲来源已变化"));
            }
        }
        let old_key = favorite_key(tx, track, false)?;
        let old_state: Option<String> = if let Some(key) = &old_key {
            tx.query_row(
                "SELECT state FROM personal_preference_values WHERE target_key=?1",
                [key],
                |r| r.get(0),
            )
            .optional()?
        } else {
            None
        };
        let exact = favorite && matches!(old_state.as_deref(), Some("none" | "ban"));
        let mut matched = Vec::new();
        for slot in existing.candidates(track, &versions)? {
            let (_, member) = existing.slots[slot].as_ref().unwrap();
            if member["id"] == track["id"]
                && crate::playlist_migration::source_key(member)? != source_key
            {
                return Err(DbError::invalid_arg(
                    "收藏中已存在相同 ID 的其他来源，请先核对来源",
                ));
            }
            if member["id"] == track["id"]
                || (!exact && crate::logical_tracks::can_share(member, track, &versions)?)
            {
                matched.push(slot);
            }
        }
        if favorite {
            let present = !matched.is_empty();
            if !present {
                favorite_key(tx, track, true)?;
                let position: i64 = tx.query_row(
                    "SELECT COALESCE(MAX(position),-1)+1 FROM playlist_items WHERE playlist_id=?1",
                    [&playlist],
                    |r| r.get(0),
                )?;
                let path = track["filePath"].as_str().unwrap_or("");
                let entry_id = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",rusqlite::params![playlist,position,entry_id,id,source,path,crate::identity::reverse_playlist_path(path),track.to_string(),now])?;
                existing.insert(entry_id, track.clone(), &versions);
                changed = true;
            }
        } else {
            for slot in matched {
                let (entry, member) = existing.slots[slot].take().unwrap();
                changed |= tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",
                    rusqlite::params![playlist, entry],
                )? > 0;
                tx.execute(
                    "UPDATE tracks SET is_favorite=0 WHERE id=?1",
                    [member["id"].as_str().unwrap_or("")],
                )?;
            }
        }
    }
    if changed {
        let after = favorite_members(tx)?;
        let mut new_keys = HashSet::new();
        for (_, member) in &after {
            if let Some(key) = favorite_key(tx, member, true)? {
                new_keys.insert(key);
            }
        }
        for (keys, state) in [
            (old_keys.difference(&new_keys).collect::<Vec<_>>(), "none"),
            (
                new_keys.difference(&old_keys).collect::<Vec<_>>(),
                "favorite",
            ),
        ] {
            for key in keys {
                let old: Option<String> = tx
                    .query_row(
                        "SELECT state FROM personal_preference_values WHERE target_key=?1",
                        [key],
                        |r| r.get(0),
                    )
                    .optional()?;
                if old.as_deref() == Some(state)
                    || (state == "none" && old.as_deref() != Some("favorite"))
                {
                    continue;
                }
                tx.execute("INSERT INTO personal_preference_values(target_key,state,updated_at,revision) VALUES(?1,?2,?3,1) ON CONFLICT(target_key) DO UPDATE SET state=excluded.state,updated_at=excluded.updated_at,revision=personal_preference_values.revision+1",rusqlite::params![key,state,now])?;
                tx.execute("INSERT INTO personal_preference_history(target_key,state,changed_at,source) VALUES(?1,?2,?3,'native-search')",rusqlite::params![key,state,now])?;
            }
        }
        for (_, member) in &after {
            tx.execute(
                "UPDATE tracks SET is_favorite=1 WHERE id=?1",
                [member["id"].as_str().unwrap_or("")],
            )?;
        }
        let entries = {
            let mut read = tx.prepare(
                "SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
            )?;
            read.query_map([&playlist], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (position, id) in entries.iter().enumerate() {
            tx.execute(
                "UPDATE playlist_items SET position=?2 WHERE entry_id=?1",
                rusqlite::params![id, position as i64],
            )?;
        }
        tx.execute(
            "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
            rusqlite::params![playlist, now],
        )?;
        crate::library::bump_browse_revision_tx(tx, "playlists", now)?;
    }
    if changed {
        crate::library::bump_browse_revision_tx(tx, "metadata", now)?;
        crate::library::bump_browse_revision_tx(tx, "catalog", now)?;
    }
    cancelled(Some(cancel))?;
    Ok(())
}

pub(crate) fn favorite_members(conn: &Connection) -> DbResult<Vec<(String, Value)>> {
    let mut read=conn.prepare("SELECT i.entry_id,i.track_id,i.snapshot_json FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing=1 ORDER BY i.position")?;
    let mut rows = read.query([])?;
    let mut members = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(1)?;
        let value = if let Some(raw) = row.get::<_, Option<String>>(2)? {
            Some(serde_json::from_str(&raw)?)
        } else {
            get_track_by_id_conn(conn, &id)?
                .map(|t| track_data(conn, &t))
                .transpose()?
        };
        if let Some(value) = value {
            members.push((row.get(0)?, value));
        }
    }
    Ok(members)
}

pub(crate) fn favorite_key(conn: &Connection, track: &Value, retain: bool) -> DbResult<Option<String>> {
    let key = crate::playlist_migration::source_key(track)?;
    let mut recording: Option<String> = conn
        .query_row(
            "SELECT recording_id FROM catalog_sources WHERE source_key=?1",
            [&key],
            |r| r.get(0),
        )
        .optional()?;
    let provider = track["source"].as_str().unwrap_or("local");
    if recording.is_none()
        && retain
        && !matches!(
            provider,
            "network" | "radio" | "podcast" | "playlist-import"
        )
    {
        let entity=conn.query_row("SELECT entity_id FROM catalog_aliases WHERE namespace='source.recording' AND key=?1",[&key],|r|r.get::<_,String>(0)).optional()?.unwrap_or_else(||format!("music_{}",uuid::Uuid::new_v4()));
        conn.execute("INSERT OR IGNORE INTO catalog_entities(id,kind,title,artist,identity) VALUES(?1,'recording',?2,?3,'source')",rusqlite::params![entity,track["title"].as_str().unwrap_or(""),track["artist"].as_str().unwrap_or("")])?;
        conn.execute("INSERT OR IGNORE INTO catalog_aliases(namespace,key,entity_id) VALUES('source.recording',?1,?2)",rusqlite::params![key,entity])?;
        let mut display = track.clone();
        for field in [
            "filePath",
            "streamUrl",
            "playbackUrl",
            "url",
            "headers",
            "cookie",
        ] {
            display.as_object_mut().unwrap().remove(field);
        }
        conn.execute("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES(?1,?2,?3,?4,?5,?6,'unknown')",rusqlite::params![format!("source_{}",uuid::Uuid::new_v4()),key,provider,track["id"].as_str().unwrap_or(""),entity,display.to_string()])?;
        recording = Some(entity);
    }
    let Some(recording) = recording else {
        return Ok(None);
    };
    let target:Option<String>=conn.query_row("SELECT target_id FROM metadata_identity_links WHERE entity_id=?1 AND kind='recording' AND state='confirmed'",[&recording],|r|r.get(0)).optional()?.flatten();
    Ok(Some(if let Some(target) = target {
        crate::personal::build_target_key("identity", "recording", &target)
    } else {
        crate::personal::build_target_key("entity", "recording", &recording)
    }))
}

pub fn favorite_states(db: &TwilightDb, tracks: &[Value]) -> DbResult<Vec<bool>> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let result = favorite_states_tx(&tx, tracks.iter().map(Ok))?;
        tx.commit()?;
        Ok(result)
    })
}

pub(crate) fn favorite_states_tx<T: std::borrow::Borrow<Value>>(
    tx: &Connection,
    tracks: impl Iterator<Item = DbResult<T>>,
) -> DbResult<Vec<bool>> {
    let (_, versions) = read_versions(tx)?;
    let members = FavoriteIndex::from_members(favorite_members(tx)?, &versions);
    let mut out = Vec::new();
    for track in tracks {
        let value = track?;
        let track = value.borrow();
        let key = favorite_key(tx, track, false)?.unwrap_or_else(|| {
            crate::personal::build_target_key("entity", "track", track["id"].as_str().unwrap_or(""))
        });
        let state: Option<String> = tx
            .query_row(
                "SELECT state FROM personal_preference_values WHERE target_key=?1",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        let mut favorite = state.as_deref() == Some("favorite");
        if state.is_none() {
            for slot in members.candidates(track, &versions)? {
                let (_, member) = members.slots[slot].as_ref().unwrap();
                if crate::logical_tracks::can_share(member, track, &versions)? {
                    favorite = true;
                    break;
                }
            }
        }
        out.push(favorite);
    }
    Ok(out)
}

pub fn track_data(conn: &Connection, track: &TrackRecord) -> DbResult<Value> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
            [&track.id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    track_data_with_payload(track, raw.as_deref())
}
/// Hydrate the normal local track DTO when the caller has already read its source
/// payload in the same database snapshot.
pub fn track_data_with_payload(track: &TrackRecord, raw: Option<&str>) -> DbResult<Value> {
    let mut value: Value = raw
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_else(|| json!({}));
    if !value.is_object() {
        return Err(DbError::invalid_arg("歌曲来源记录不是对象"));
    }
    for (key, part) in [
        ("id", json!(track.id)),
        ("source", json!(track.source)),
        ("title", json!(track.title)),
        ("artist", json!(track.artist)),
        ("album", json!(track.album)),
        ("genre", json!(track.genre)),
        ("filePath", json!(track.portable_path)),
        ("fileName", json!(track.file_name)),
        ("duration", json!(track.duration)),
        ("format", json!(track.codec)),
        ("bitDepth", json!(track.bits_per_sample)),
        ("sampleRate", json!(track.sample_rate)),
        ("bitrate", json!(track.bitrate)),
        ("cover", json!(track.cover_ref)),
        ("coverSource", json!(track.cover_source)),
        ("favorite", json!(track.is_favorite)),
        ("playCount", json!(track.play_count)),
        ("lastPlayed", json!(track.last_played_at)),
    ] {
        value[key] = part;
    }
    value.as_object_mut().unwrap().remove("queueEntryId");
    if let Some(start) = track.cue_start_sec {
        if !value["cueRange"].is_object() {
            value["cueRange"] = json!({});
        }
        value["cueRange"]["startSeconds"] = start.into();
        value["cueRange"]["endSeconds"] = track.cue_end_sec.into();
    }
    if let Some(index) = track.sacd_iso_track {
        // v8 scans retained the true engine URI alongside an abbreviated "area:index".
        // Only that observed URI may become a source selector; the playback fallback below cannot.
        if value["subTrack"].as_str().is_some_and(|s| !s.contains('?'))
            && let Some(uri) = value["sacdSource"]
                .as_str()
                .filter(|s| s.contains('?'))
                .map(str::to_owned)
        {
            value["subTrack"] = uri.into();
        }
        if !value["sacdSource"].is_string() {
            value["sacdSource"] = value["subTrack"]
                .as_str()
                .filter(|s| s.contains("?area="))
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{}?area=2ch&track={index}", track.portable_path))
                .into();
        }
    }
    Ok(value)
}

struct Candidate {
    rowid: i64,
    id: String,
    title: String,
    artist: String,
    lossless: bool,
    score: f64,
    preferred: bool,
}
fn preferred_ids(conn: &Connection, versions: &Versions) -> DbResult<HashSet<String>> {
    let paths: HashSet<String> = versions
        .preferred_keys()
        .filter_map(|key| {
            let value: Value = serde_json::from_str(key).ok()?;
            (value[0] == "local")
                .then(|| value[1].as_str().map(str::to_owned))
                .flatten()
        })
        .collect();
    let mut ids = HashSet::new();
    if paths.is_empty() {
        return Ok(ids);
    }
    let mut stmt = conn.prepare("SELECT id,portable_path FROM tracks WHERE source='local'")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(1)?;
        let normalized = if path.as_bytes().get(1) == Some(&b':') {
            path.to_lowercase()
        } else {
            path
        };
        if !paths.contains(&normalized) {
            continue;
        }
        let id: String = row.get(0)?;
        if let Some(track) = get_track_by_id_conn(conn, &id)?
            && versions.preferred(&track_data(conn, &track)?)?
        {
            ids.insert(id);
        }
    }
    Ok(ids)
}
fn candidates(
    conn: &Connection,
    query: &Query,
    preferred_ids: &HashSet<String>,
    cancel: Option<&AtomicBool>,
) -> DbResult<Vec<Candidate>> {
    let mut stmt=conn.prepare("SELECT t.rowid_seq,t.id,t.title,t.artist,t.album,t.file_name,t.pinyin_title,t.pinyin_artist,t.pinyin_album,t.is_lossless,t.is_favorite,t.play_count,t.last_played_at,coalesce(p.state='ban',json_extract(e.source_payload_json,'$.banned')=1,0) FROM tracks t LEFT JOIN track_ext e ON e.track_id=t.id LEFT JOIN personal_preference_values p ON p.target_key=json_array('entity','track',t.id) ORDER BY t.rowid_seq")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    let mut count = 0;
    while let Some(r) = rows.next()? {
        count += 1;
        if count % 64 == 0 {
            cancelled(cancel)?;
        }
        let title: String = r.get(2)?;
        let artist: String = r.get(3)?;
        let album: String = r.get(4)?;
        let file: String = r.get(5)?;
        let mut fields = Fields::new(&title, &artist, &album, &file);
        for (i, column) in [(3, 6), (4, 7), (5, 8)] {
            fields.normalized[i] = r.get(column)?;
        }
        if !fields.matches(query, true) {
            continue;
        }
        let id: String = r.get(1)?;
        let preferred = preferred_ids.contains(&id);
        let signals = Signals {
            favorite: r.get::<_, i64>(10)? != 0,
            banned: r.get::<_, i64>(13)? != 0,
            play_count: r.get::<_, i64>(11)? as f64,
            last_played: r.get::<_, i64>(12)? as f64,
        };
        out.push(Candidate {
            rowid: r.get(0)?,
            id,
            title,
            artist,
            lossless: r.get::<_, i64>(9)? != 0,
            score: score(&fields, query, true, &signals).total,
            preferred,
        });
    }
    Ok(out)
}
// Local-only search is an insertion-order metadata filter, not a relevance search.
// Read only its six matching fields, and retain IDs instead of materializing the library.
fn local_ids(
    conn: &Connection,
    needle: &str,
    cancel: Option<&AtomicBool>,
) -> DbResult<Vec<String>> {
    let mut stmt = conn.prepare("SELECT id,title,artist,album,pinyin_title,pinyin_artist,pinyin_album FROM tracks ORDER BY rowid_seq")?;
    let mut rows = stmt.query([])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        cancelled(cancel)?;
        for i in 1..=6 {
            let raw = row
                .get_ref(i)?
                .as_str()
                .map_err(|e| DbError::invalid_arg(e.to_string()))?;
            let matches = if i <= 3 {
                crate::search_relevance::normalize(raw).contains(needle)
            } else {
                raw.contains(needle)
            };
            if matches {
                ids.push(row.get(0)?);
                break;
            }
        }
    }
    Ok(ids)
}
pub fn page(
    db: &TwilightDb,
    query: &str,
    offset: usize,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> DbResult<Page> {
    page_with_scope(db, query, offset, limit, cancel, true)
}

/// The original local-only page uses a contiguous metadata query and insertion order.
/// It excludes filename matching, spelling correction and unified relevance sorting.
pub fn local_page(
    db: &TwilightDb,
    query: &str,
    offset: usize,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> DbResult<Page> {
    page_with_scope(db, query, offset, limit, cancel, false)
}

fn page_with_scope(
    db: &TwilightDb,
    query: &str,
    offset: usize,
    limit: usize,
    cancel: Option<&AtomicBool>,
    unified: bool,
) -> DbResult<Page> {
    if !(1..=100).contains(&limit) || offset > i64::MAX as usize {
        return Err(DbError::invalid_arg("搜索分页无效"));
    }
    cancelled(cancel)?;
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let library_revision = get_browse_revision_conn(&tx, "library")?;
        let (version_stamp, versions) = read_versions(&tx)?;
        let mut q = Query::new(query);
        let ids = if q.full_normalized.is_empty() {
            Vec::new()
        } else if !unified {
            local_ids(&tx, &q.full_normalized, cancel)?
        } else {
            let preferred = preferred_ids(&tx, &versions)?;
            let mut found = candidates(&tx, &q, &preferred, cancel)?;
            if found.is_empty() && q.tokens.iter().any(|t| tolerance(t) > 0) {
                let mut index = Index::default();
                let mut stmt =
                    tx.prepare("SELECT title,artist,album FROM tracks ORDER BY rowid_seq")?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    cancelled(cancel)?;
                    index.add_track(
                        &row.get::<_, String>(0)?,
                        &row.get::<_, String>(1)?,
                        &row.get::<_, String>(2)?,
                    );
                }
                if let Some(correction) = index.suggest(query) {
                    q = Query::new(&correction.corrected_query);
                    q.typo_penalty_factor = correction.penalty_factor;
                    found = candidates(&tx, &q, &preferred, cancel)?;
                }
            }
            found.sort_by(|a, b| {
                b.preferred
                    .cmp(&a.preferred)
                    .then(b.score.total_cmp(&a.score))
                    .then(b.lossless.cmp(&a.lossless))
                    .then_with(|| title_order(&a.title, &b.title))
                    .then_with(|| title_order(&a.artist, &b.artist))
                    .then_with(|| id_order(&a.id, &b.id))
                    .then(a.rowid.cmp(&b.rowid))
            });
            found.into_iter().map(|r| r.id).collect()
        };
        cancelled(cancel)?;
        let total = ids.len();
        let mut items = Vec::new();
        for id in ids.iter().skip(offset).take(limit) {
            let track = get_track_by_id_conn(&tx, id)?
                .ok_or_else(|| DbError::NotFound("歌曲已移除".into()))?;
            let data = track_data(&tx, &track)?;
            items.push((track, data));
        }
        tx.commit()?;
        Ok(Page {
            library_revision,
            version_stamp,
            versions,
            items,
            total,
            has_more: total > offset.saturating_add(limit),
            local_query_ids: (!unified).then_some(ids),
        })
    })
}

#[cfg(test)]
mod favorite_index_tests {
    use super::*;
    use crate::logical_tracks::can_share;
    use crate::playlist_migration::source_key;

    fn track(provider: &str, id: &str, title: &str, seconds: f64) -> Value {
        json!({"source":provider,"id":id,"title":title,"artist":"Echo","duration":seconds})
    }

    #[test]
    fn indexed_candidates_preserve_source_version_and_recording_comparisons() {
        let tracks = [
            track("qa", "qa:1", "Studio", 100.),
            track("qa", "qa:2", "Studio", 100.),
            track("qb", "qb:3", "Studio", 105.),
            track("qb", "qb:4", "Studio", 120.),
            track("qc", "qc:5", "Studio (Live)", 100.),
            track("qd", "qd:6", "Different title", 60.),
            track("qe", "qe:7", "Studio", 0.),
            track("qf", "qa:1", "ID collision", 500.),
        ];
        let versions = Versions::new(vec![RecordingVersion {
            id: "manual".into(),
            sources: vec![
                source_key(&tracks[4]).unwrap(),
                source_key(&tracks[5]).unwrap(),
            ],
            preferred_source: None,
        }]);
        let mut index = FavoriteIndex::from_members(
            tracks
                .iter()
                .enumerate()
                .map(|(i, t)| (i.to_string(), t.clone()))
                .collect(),
            &versions,
        );
        index.slots[3].take();
        index.insert(
            "new".into(),
            track("qa", "qa:1", "Changed title", 200.),
            &versions,
        );
        for q in tracks.iter().chain(
            [
                track("qb", "qb:later", "Studio", 92.),
                track("qa", "qa:1", "Retagged", 500.),
            ]
            .iter(),
        ) {
            for include_ids in [false, true] {
                let matches = |i: usize| {
                    index.slots[i].as_ref().is_some_and(|(_, v)| {
                        (include_ids && q["id"] == v["id"]) || can_share(v, q, &versions).unwrap()
                    })
                };
                let expected = (0..index.slots.len())
                    .filter(|i| matches(*i))
                    .collect::<Vec<_>>();
                let actual = index
                    .candidates(q, &versions)
                    .unwrap()
                    .into_iter()
                    .filter(|i| matches(*i))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn large_distinct_library_checks_one_candidate_per_existing_favorite() {
        let versions = Versions::default();
        let n = 4096;
        let index = FavoriteIndex::from_members(
            (0..n)
                .map(|i| {
                    (
                        i.to_string(),
                        track("qa", &format!("qa:{i}"), &format!("Movement {i}"), 80.),
                    )
                })
                .collect(),
            &versions,
        );
        let checked: usize = (0..n)
            .map(|i| {
                index
                    .candidates(
                        &track("qb", &format!("qb:{i}"), &format!("Movement {i}"), 80.),
                        &versions,
                    )
                    .unwrap()
                    .len()
            })
            .sum();
        assert_eq!(checked, n);
    }
}
