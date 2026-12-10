//! Normalized personal data domains: ratings, preferences (favorite/ban), playlists,
//! tags, focus presets, acyclic genre DAG, multi-version groups, catalog/metadata,
//! listening statistics, lyrics overrides, bookmarks, and app KV domains.

use std::collections::{HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::identity::{
    normalize_logical_track_text, normalize_portable_library_path, reverse_playlist_path,
};
use crate::library::{bump_browse_revision_tx, now_epoch_ms};
use crate::pool::TwilightDb;
#[path = "listening_snapshot.rs"]
mod listening_snapshot;

/// Builds the canonical target key JSON (`["entity"|"identity", kind, id]`) matching legacy
/// `personal_rating_values`, `personal_preference_values`, and `personal_tag_assignments`.
pub fn build_target_key(scope: &str, kind: &str, id: &str) -> String {
    serde_json::json!([scope, kind, id]).to_string()
}

/// Deterministic pseudo-random rank matching legacy `focus_random_rank` (FNV-1a + Murmur3 finalizer).
pub fn focus_random_rank(seed: &str, id: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in seed
        .as_bytes()
        .iter()
        .chain(b"|".iter())
        .chain(id.as_bytes())
    {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    // Murmur3 32-bit finalizer
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35);
    hash ^= hash >> 16;
    hash
}

/// Preference state (`none`, `favorite`, `ban`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreferenceState {
    /// Neutral preference.
    None,
    /// Favorited / loved track or entity.
    Favorite,
    /// Disliked / skipped in recommendations.
    Ban,
}

impl PreferenceState {
    /// Database string form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Favorite => "favorite",
            Self::Ban => "ban",
        }
    }

    /// Parses preference string safely (defaults to `None`).
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "favorite" => Self::Favorite,
            "ban" => Self::Ban,
            _ => Self::None,
        }
    }
}

/// Sets a `1..=10` step rating (or clears when `None`) for `target_key`.
pub fn set_rating(
    db: &TwilightDb,
    target_key: &str,
    steps: Option<i64>,
    source: &str,
) -> DbResult<()> {
    if let Some(s) = steps
        && !(1..=10).contains(&s)
    {
        return Err(DbError::invalid_arg(
            "rating steps must be between 1 and 10",
        ));
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_rating_values(target_key, steps, updated_at, revision)
             VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(target_key) DO UPDATE SET
                steps = excluded.steps,
                updated_at = excluded.updated_at,
                revision = personal_rating_values.revision + 1",
            params![target_key, steps, now],
        )?;
        tx.execute(
            "INSERT INTO personal_rating_history(target_key,steps,changed_at,source,revision,reason)
             SELECT target_key,steps,updated_at,?4,revision,CASE WHEN steps IS NULL THEN 'clear' ELSE 'set' END
             FROM personal_rating_values WHERE target_key=?1 AND steps IS ?2 AND updated_at=?3",
            params![target_key, steps, now, source],
        )?;
        sync_track_rating_mirror_tx(tx, target_key, steps)?;
        bump_browse_revision_tx(tx, "metadata", now)?;
        Ok(())
    })
}

/// Fetches the current rating steps for `target_key`.
pub fn get_rating(db: &TwilightDb, target_key: &str) -> DbResult<Option<i64>> {
    db.read(|conn| {
        conn.query_row(
            "SELECT steps FROM personal_rating_values WHERE target_key = ?1",
            params![target_key],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .map(|opt| opt.flatten())
        .map_err(DbError::from)
    })
}

/// Sets `none | favorite | ban` preference for `target_key`, mirroring `tracks.is_favorite`
/// and keeping the default favorites playlist synchronized when `track_id` matches.
pub fn set_preference(
    db: &TwilightDb,
    target_key: &str,
    state: PreferenceState,
    source: &str,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
             VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(target_key) DO UPDATE SET
                state = excluded.state,
                updated_at = excluded.updated_at,
                revision = personal_preference_values.revision + 1",
            params![target_key, state.as_str(), now],
        )?;
        tx.execute(
            "INSERT INTO personal_preference_history(target_key, state, changed_at, source) VALUES (?1, ?2, ?3, ?4)",
            params![target_key, state.as_str(), now, source],
        )?;
        sync_track_favorite_mirror_tx(tx, target_key, state == PreferenceState::Favorite, now)?;
        bump_browse_revision_tx(tx, "metadata", now)?;
        Ok(())
    })
}

/// Fetches the current preference state for `target_key`.
pub fn get_preference(db: &TwilightDb, target_key: &str) -> DbResult<PreferenceState> {
    db.read(|conn| {
        let s: Option<String> = conn
            .query_row(
                "SELECT state FROM personal_preference_values WHERE target_key = ?1",
                params![target_key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(s.as_deref()
            .map(PreferenceState::parse)
            .unwrap_or(PreferenceState::None))
    })
}

/// A context selection toggles as a group: remove if all are favorites, otherwise favorite all.
/// Identity validation and every preference/mirror/history write share one transaction.
pub fn toggle_track_favorites(
    db: &TwilightDb,
    tracks: &[crate::library::TrackRecord],
) -> DbResult<bool> {
    if tracks.is_empty() {
        return Err(DbError::invalid_arg("empty favorite selection"));
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        crate::library::validate_track_fences(tx, tracks)?;
        let mut all_favorite = true;
        for track in tracks {
            let key = build_target_key("entity", "track", &track.id);
            let state: Option<String> = tx.query_row("SELECT state FROM personal_preference_values WHERE target_key=?1", [&key], |r|r.get(0)).optional()?;
            all_favorite &= state.as_deref() == Some("favorite");
        }
        let favorite = !all_favorite;
        let state = if favorite { "favorite" } else { "none" };
        for track in tracks {
            let key = build_target_key("entity", "track", &track.id);
            tx.execute("INSERT INTO personal_preference_values(target_key,state,updated_at,revision) VALUES(?1,?2,?3,1)
                ON CONFLICT(target_key) DO UPDATE SET state=excluded.state,updated_at=excluded.updated_at,revision=personal_preference_values.revision+1", params![key,state,now])?;
            tx.execute("INSERT INTO personal_preference_history(target_key,state,changed_at,source) VALUES(?1,?2,?3,'native-library')", params![key,state,now])?;
            sync_track_favorite_mirror_tx(tx,&key,favorite,now)?;
        }
        bump_browse_revision_tx(tx,"metadata",now)?;
        Ok(favorite)
    })
}

fn extract_target_entity_id(target_key: &str) -> Option<String> {
    let arr: Vec<String> = serde_json::from_str(target_key).ok()?;
    match arr.as_slice() {
        [_, kind, id] if matches!(kind.as_str(), "recording" | "track") => Some(id.clone()),
        _ => None,
    }
}

fn sync_track_rating_mirror_tx(
    tx: &Transaction<'_>,
    target_key: &str,
    steps: Option<i64>,
) -> DbResult<()> {
    if let Some(id) = extract_target_entity_id(target_key) {
        tx.execute(
            "UPDATE tracks SET rating_steps = ?1 WHERE id = ?2 OR recording_key = ?2 OR logical_track_key = ?2",
            params![steps, id],
        )?;
    }
    Ok(())
}

fn sync_track_favorite_mirror_tx(
    tx: &Transaction<'_>,
    target_key: &str,
    is_fav: bool,
    now: i64,
) -> DbResult<()> {
    if let Some(id) = extract_target_entity_id(target_key) {
        tx.execute(
            "UPDATE tracks SET is_favorite = ?1 WHERE id = ?2 OR recording_key = ?2 OR logical_track_key = ?2",
            params![i64::from(is_fav), id],
        )?;
        // Also synchronize default favorites-backing playlist if one exists.
        let fav_pl: Option<String> = tx
            .query_row(
                "SELECT id FROM playlists WHERE is_favorites_backing = 1 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(pl_id) = fav_pl {
            let mut changed = 0;
            if is_fav {
                let exists: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2 LIMIT 1",
                        params![pl_id, id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    let next_pos: i64 = tx.query_row(
                        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?1",
                        params![pl_id],
                        |r| r.get(0),
                    )?;
                    let track = crate::library::get_track_by_id_conn(tx, &id)?;
                    let source = track.as_ref().map_or("local", |t| t.source.as_str());
                    let path = track.as_ref().map_or("", |t| t.portable_path.as_str());
                    let snapshot=track.as_ref().map(|t|serde_json::json!({"id":t.id,"title":t.title,"artist":t.artist,"album":t.album,"source":t.source,"filePath":t.portable_path,"duration":t.duration,"cover":t.cover_ref}).to_string());
                    changed=tx.execute(
                        "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, added_at,snapshot_json)
                         VALUES (?1, ?2, ?3, ?4, ?6, ?7, ?8, ?5,?9)",
                        params![pl_id, next_pos, Uuid::new_v4().to_string(), id, now,source,path,reverse_playlist_path(path),snapshot],
                    )?;
                }
            } else {
                changed = tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2",
                    params![pl_id, id],
                )?;
            }
            if changed > 0 {
                tx.execute(
                    "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
                    params![pl_id, now],
                )?;
                bump_browse_revision_tx(tx, "playlists", now)?;
            }
        }
    }
    Ok(())
}

/// Playlist entry input when saving or syncing a playlist.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItemInput {
    /// Optional occurrence ID (UUID generated if empty).
    pub entry_id: Option<String>,
    /// Track ID.
    pub track_id: String,
    /// Provider (`local`, `ncm`, etc.).
    pub source: String,
    /// Original file path or URI (used for suffix recovery).
    pub file_path: String,
    /// Optional JSON snapshot for missing/remote tracks.
    pub snapshot_json: Option<String>,
    /// Epoch ms when added.
    pub added_at: i64,
}

/// Stored playlist header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRecord {
    /// Playlist ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Playlist kind (`manual`, `favorites`, `aggregate`, `imported`).
    pub kind: String,
    /// Description text.
    pub description: String,
    /// Cover handle.
    pub cover_ref: Option<String>,
    /// Whether this playlist backs the Favorites preference state.
    pub is_favorites_backing: bool,
    /// Legacy smart-filter payload; current aggregate playlists combine source variants.
    pub aggregate_rule_json: Option<String>,
    /// External file path if imported (`.m3u8`, `.xspf`, etc.).
    pub external_source_path: Option<String>,
    /// Optimistic revision.
    pub revision: i64,
    /// Number of items currently in playlist.
    pub item_count: i64,
    /// Updated timestamp.
    pub updated_at: i64,
    /// Pin/source filters, variant preferences and external import lineage.
    #[serde(default = "empty_playlist_metadata")]
    pub metadata_json: String,
}

fn empty_playlist_metadata() -> String {
    "{}".into()
}

/// Stored playlist item row.
pub fn ensure_default_favorites_playlist(db: &TwilightDb) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx|{
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE is_favorites_backing=1)",[],|r|r.get(0))?;
        if exists {return Ok(());}
        let collision:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id='pl_favorites')",[],|r|r.get(0))?;
        if collision {return Err(DbError::invalid_arg("默认收藏歌单标识已被其他歌单占用，现有内容未更改"));}
        tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES('pl_favorites','我收藏的音乐','manual','',1,1,?1,?1)",[now])?;
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) SELECT 'pl_favorites',ROW_NUMBER() OVER (ORDER BY rowid_seq)-1,'favorite-'||rowid_seq,id,source,portable_path,portable_path_rev,json_object('id',id,'title',title,'artist',artist,'album',album,'duration',duration,'source',source,'filePath',portable_path,'cover',cover_ref),?1 FROM tracks WHERE is_favorite=1",[now])?;
        bump_browse_revision_tx(tx,"playlists",now)?;Ok(())
    })
}

/// Stored playlist item row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItemRecord {
    /// Owning playlist ID.
    pub playlist_id: String,
    /// 0-based order position.
    pub position: i64,
    /// Occurrence ID.
    pub entry_id: String,
    /// Track ID.
    pub track_id: String,
    /// Source provider.
    pub source: String,
    /// Normalized path.
    pub portable_path: String,
    /// Reversed path for suffix recovery.
    pub portable_path_rev: String,
    /// Optional track snapshot JSON.
    pub snapshot_json: Option<String>,
    /// Added timestamp.
    pub added_at: i64,
    /// External occurrence with resolution/manual binding and its own edit revision.
    #[serde(default)]
    pub external_entry_json: Option<String>,
}

/// Append selected tracks to the current playlist contents, preserving concurrent metadata and
/// existing occurrence IDs. Same-name creation reuses a local manual playlist; aggregate names
/// live in a separate namespace. The caller's captured track versions are verified atomically.
pub fn append_tracks_to_manual_playlist(
    db: &TwilightDb,
    playlist_id: Option<&str>,
    create_name: &str,
    tracks: &[crate::library::TrackRecord],
) -> DbResult<(String, usize)> {
    append_tracks_to_manual_playlist_cancellable(db, playlist_id, create_name, tracks, None)
}

pub fn append_tracks_to_manual_playlist_cancellable(
    db: &TwilightDb,
    playlist_id: Option<&str>,
    create_name: &str,
    tracks: &[crate::library::TrackRecord],
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> DbResult<(String, usize)> {
    db.write(|tx| {
        crate::library::validate_track_fences(tx, tracks)?;
        append_manual_tx(
            tx,
            playlist_id,
            create_name,
            tracks.iter().map(Ok),
            cancelled,
        )
    })
}

/// Stream ordered members through the caller's fenced transaction.
pub(crate) fn append_manual_tx<T: std::borrow::Borrow<crate::library::TrackRecord>>(
    tx: &rusqlite::Transaction<'_>,
    playlist_id: Option<&str>,
    create_name: &str,
    tracks: impl Iterator<Item = DbResult<T>>,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> DbResult<(String, usize)> {
    let check_cancel = || {
        if cancelled.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
            Err(DbError::invalid_arg("歌单操作已取消"))
        } else {
            Ok(())
        }
    };
    check_cancel()?;
    let name = if playlist_id.is_none() {
        crate::playlist_lifecycle::normalize_playlist_name(create_name)?
    } else {
        String::new()
    };
    let now = now_epoch_ms();
    let current: Option<(String, String, Option<String>)> = if let Some(id) = playlist_id {
        tx.query_row(
            "SELECT id,kind,external_source_path FROM playlists WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
    } else {
        tx.query_row("SELECT id,kind,external_source_path FROM playlists WHERE name=?1 AND kind!='aggregate' ORDER BY created_at LIMIT 1",[&name],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?
    };
    let id = if let Some((id, kind, external)) = current {
        if kind != "manual" || external.is_some() {
            return Err(DbError::invalid_arg(
                "同名歌单不是可写的普通歌单，请使用其他名称或通过原音源管理",
            ));
        }
        id
    } else if playlist_id.is_some() {
        return Err(DbError::NotFound("目标歌单已被删除".into()));
    } else {
        let id = format!("pl_{}", Uuid::new_v4());
        tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES(?1,?2,'manual','',0,1,?3,?3)",params![id,name,now])?;
        id
    };
    let mut known = HashSet::new();
    {
        let mut statement =
            tx.prepare("SELECT track_id FROM playlist_items WHERE playlist_id=?1")?;
        for track in statement.query_map([&id], |r| r.get::<_, String>(0))? {
            known.insert(track?);
        }
    }
    let mut position: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position),-1)+1 FROM playlist_items WHERE playlist_id=?1",
        [&id],
        |r| r.get(0),
    )?;
    let mut added = 0;
    for track in tracks {
        let record = track?;
        let track = record.borrow();
        check_cancel()?;
        if !known.insert(track.id.clone()) {
            continue;
        }
        let mut snapshot = serde_json::to_value(track)?;
        snapshot["filePath"] = track.portable_path.clone().into();
        snapshot["cover"] = track.cover_ref.clone().into();
        let snapshot = serde_json::to_string(&snapshot)?;
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![id,position,Uuid::new_v4().to_string(),track.id,track.source,track.portable_path,reverse_playlist_path(&track.portable_path),snapshot,now])?;
        position += 1;
        added += 1;
    }
    if added > 0 {
        tx.execute(
            "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
            params![id, now],
        )?;
    }
    bump_browse_revision_tx(tx, "playlists", now)?;
    check_cancel()?;
    Ok((id, added))
}

/// Remove captured track identities from a manual playlist's current contents atomically.
pub fn remove_tracks_from_manual_playlist(
    db: &TwilightDb,
    playlist_id: &str,
    tracks: &[crate::library::TrackRecord],
) -> DbResult<usize> {
    let now = now_epoch_ms();
    db.write(|tx| {
        crate::library::validate_track_fences(tx, tracks)?;
        let kind: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT kind,external_source_path FROM playlists WHERE id=?1",
                [playlist_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (kind, external) = kind.ok_or_else(|| DbError::NotFound("歌单已被删除".into()))?;
        if kind != "manual" || external.is_some() {
            return Err(DbError::invalid_arg("此歌单需要通过原始来源修改"));
        }
        let mut changed = 0;
        let mut seen = HashSet::new();
        for track in tracks {
            if seen.insert(&track.id) {
                changed += tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id=?1 AND track_id=?2",
                    params![playlist_id, track.id],
                )?;
            }
        }
        if changed > 0 {
            let remaining = {
                let mut stmt = tx.prepare(
                    "SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
                )?;
                stmt.query_map([playlist_id], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for (index, entry) in remaining.iter().enumerate() {
                tx.execute(
                    "UPDATE playlist_items SET position=?1 WHERE playlist_id=?2 AND entry_id=?3",
                    params![index as i64, playlist_id, entry],
                )?;
            }
            tx.execute(
                "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
                params![playlist_id, now],
            )?;
            bump_browse_revision_tx(tx, "playlists", now)?;
        }
        Ok(changed)
    })
}

/// Upserts a normalized playlist and replaces its item list atomically.
#[allow(clippy::too_many_arguments)]
pub fn upsert_playlist(
    db: &TwilightDb,
    id: &str,
    name: &str,
    kind: &str,
    description: &str,
    cover_ref: Option<&str>,
    is_favorites_backing: bool,
    aggregate_rule_json: Option<&str>,
    external_source_path: Option<&str>,
    items: &[PlaylistItemInput],
) -> DbResult<()> {
    let now = now_epoch_ms();
    let norm_ext = external_source_path.map(normalize_portable_library_path);
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlists(id, name, kind, description, cover_ref, is_favorites_backing, aggregate_rule_json, external_source_path, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                kind = excluded.kind,
                description = excluded.description,
                cover_ref = COALESCE(excluded.cover_ref, playlists.cover_ref),
                is_favorites_backing = excluded.is_favorites_backing,
                aggregate_rule_json = excluded.aggregate_rule_json,
                external_source_path = excluded.external_source_path,
                revision = playlists.revision + 1,
                updated_at = excluded.updated_at",
            params![
                id,
                name,
                kind,
                description,
                cover_ref,
                i64::from(is_favorites_backing),
                aggregate_rule_json,
                norm_ext,
                now,
            ],
        )?;
        tx.execute("DELETE FROM playlist_items WHERE playlist_id = ?1", params![id])?;
        let mut ins = tx.prepare_cached(
            "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (idx, item) in items.iter().enumerate() {
            let eid = item
                .entry_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let portable = normalize_portable_library_path(&item.file_path);
            let rev = reverse_playlist_path(&portable);
            ins.execute(params![
                id,
                idx as i64,
                eid,
                item.track_id,
                item.source,
                portable,
                rev,
                item.snapshot_json,
                if item.added_at > 0 { item.added_at } else { now },
            ])?;
        }
        drop(ins);
        bump_browse_revision_tx(tx, "playlists", now)?;
        Ok(())
    })
}

/// Append a complete queue to the same-named saved playlist in one transaction.
/// Manual playlists merge track identities; the playback queue keeps its occurrences.
pub fn save_queue_as_playlist(
    db: &TwilightDb,
    queue_id: &str,
    expected_revision: i64,
    name: &str,
) -> DbResult<String> {
    let now = now_epoch_ms();
    db.write(|tx| {
        let queue = crate::queue::get_queue_snapshot_conn(tx, queue_id)?;
        if queue.revision != expected_revision {
            return Err(DbError::StaleRevision { expected: expected_revision, actual: queue.revision });
        }
        let id = crate::playlist_membership::target_by_name(tx, name, now)?;
        let mut available = 0;
        for offset in (0..queue.total).step_by(200) {
            let mut tracks = Vec::new();
            for entry in crate::queue::load_queue_entries_range(tx, queue_id, offset, 200)? {
                // Like Core's queue pages, removed tracks with no retained snapshot
                // do not become empty saved-playlist members.
                if entry.track.is_none() && entry.snapshot_json.is_none() {
                    continue;
                }
                let mut snapshot = crate::queue_playlist::snapshot(tx, &entry)?;
                if snapshot["source"].as_str().is_none_or(str::is_empty)
                    && let Some(provider) = snapshot["provider"].as_str()
                {
                    snapshot["source"] = provider.to_owned().into();
                }
                tracks.push(snapshot);
            }
            available += tracks.len();
            crate::playlist_membership::append_tx(tx, &id, &tracks, now)?;
        }
        if available == 0 {
            return Err(DbError::invalid_arg("队列中没有可保存的歌曲，请刷新后重试"));
        }
        Ok(id)
    })
}

/// Lists all playlists ordered by `is_favorites_backing DESC, updated_at DESC`.
pub fn list_playlists(db: &TwilightDb) -> DbResult<Vec<PlaylistRecord>> {
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.name, p.kind, p.description, p.cover_ref, p.is_favorites_backing,
                    p.aggregate_rule_json, p.external_source_path, p.revision,
                    (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id), p.updated_at, p.metadata_json
             FROM playlists p
             ORDER BY p.is_favorites_backing DESC, p.updated_at DESC",
        )?;
        stmt.query_map([], |r| {
            Ok(PlaylistRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                description: r.get(3)?,
                cover_ref: r.get(4)?,
                is_favorites_backing: r.get::<_, i64>(5)? != 0,
                aggregate_rule_json: r.get(6)?,
                external_source_path: r.get(7)?,
                revision: r.get(8)?,
                item_count: r.get(9)?,
                updated_at: r.get(10)?,
                metadata_json: r.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(DbError::from)
    })
}

/// Reads ordered items for a playlist.
pub fn get_playlist_items(db: &TwilightDb, playlist_id: &str) -> DbResult<Vec<PlaylistItemRecord>> {
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at, external_entry_json
             FROM playlist_items WHERE playlist_id = ?1 ORDER BY position ASC",
        )?;
        stmt.query_map(params![playlist_id], |r| {
            Ok(PlaylistItemRecord {
                playlist_id: r.get(0)?,
                position: r.get(1)?,
                entry_id: r.get(2)?,
                track_id: r.get(3)?,
                source: r.get(4)?,
                portable_path: r.get(5)?,
                portable_path_rev: r.get(6)?,
                snapshot_json: r.get(7)?,
                added_at: r.get(8)?,
                external_entry_json: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(DbError::from)
    })
}

/// Normalizes a personal tag name matching `normalizeMusicTagName`.
pub fn normalize_music_tag_name(raw: &str) -> String {
    normalize_logical_track_text(Some(raw))
}

/// Creates or updates a personal tag and returns its `id`.
pub fn create_or_get_tag(
    db: &TwilightDb,
    display_name: &str,
    color: Option<&str>,
) -> DbResult<String> {
    let trimmed = display_name.trim();
    let normalized = normalize_music_tag_name(trimmed);
    if normalized.is_empty() {
        return Err(DbError::invalid_arg("tag name cannot be empty"));
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        if let Some(existing) = tx
            .query_row(
                "SELECT id FROM personal_tags WHERE normalized_name = ?1",
                params![normalized],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(existing);
        }
        let id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO personal_tags(id, normalized_name, display_name, color, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![id, normalized, trimmed, color, now],
        )?;
        Ok(id)
    })
}

/// Assigns `tag_id` to `target_key`.
pub fn assign_tag(db: &TwilightDb, tag_id: &str, target_key: &str) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_tag_assignments(tag_id, target_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?3)
             ON CONFLICT(tag_id, target_key) DO UPDATE SET updated_at = excluded.updated_at",
            params![tag_id, target_key, now],
        )?;
        tx.execute(
            "INSERT INTO personal_tag_history(tag_id, target_key, action, changed_at) VALUES (?1, ?2, 'add', ?3)",
            params![tag_id, target_key, now],
        )?;
        bump_browse_revision_tx(tx, "metadata", now)?;
        Ok(())
    })
}

/// Removes `tag_id` from `target_key`.
pub fn unassign_tag(db: &TwilightDb, tag_id: &str, target_key: &str) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "DELETE FROM personal_tag_assignments WHERE tag_id = ?1 AND target_key = ?2",
            params![tag_id, target_key],
        )?;
        tx.execute(
            "INSERT INTO personal_tag_history(tag_id, target_key, action, changed_at) VALUES (?1, ?2, 'remove', ?3)",
            params![tag_id, target_key, now],
        )?;
        bump_browse_revision_tx(tx, "metadata", now)?;
        Ok(())
    })
}

/// Saves or updates a Focus preset AST (`personal_focus_presets`).
pub fn save_focus_preset(
    db: &TwilightDb,
    id: &str,
    name: &str,
    description: &str,
    ast_json: &str,
    sort_order: i64,
    is_pinned: bool,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_focus_presets(id, name, description, ast_json, sort_order, is_pinned, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                ast_json = excluded.ast_json,
                sort_order = excluded.sort_order,
                is_pinned = excluded.is_pinned,
                updated_at = excluded.updated_at",
            params![
                id,
                name,
                description,
                ast_json,
                sort_order,
                i64::from(is_pinned),
                now,
            ],
        )?;
        Ok(())
    })
}

/// Ensures the source dictionary, hierarchy and wildcard aliases are present.
pub fn seed_builtin_genres(db: &TwilightDb) -> DbResult<()> {
    db.write(|tx| crate::genre_dictionary::install(tx))
}

/// Inserts a directed parent -> child edge in `music_genre_edges`, rejecting any edge that
/// would introduce a cycle in the genre DAG.
pub fn add_genre_edge(
    db: &TwilightDb,
    parent_genre_id: &str,
    child_genre_id: &str,
) -> DbResult<()> {
    if parent_genre_id == child_genre_id {
        return Err(DbError::invalid_arg(
            "genre edge cannot be self-referential",
        ));
    }
    db.write(|tx| {
        // Check if `parent_genre_id` is already reachable from `child_genre_id` (would form a cycle).
        if is_genre_reachable(tx, child_genre_id, parent_genre_id)? {
            return Err(DbError::invalid_arg(format!(
                "adding genre edge {parent_genre_id} -> {child_genre_id} would create a cycle"
            )));
        }
        if tx.execute(
            "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
            params![parent_genre_id, child_genre_id],
        )?>0{crate::library::bump_browse_revision_tx(tx,"genres",now_epoch_ms())?;}
        Ok(())
    })
}

fn is_genre_reachable(conn: &Connection, start: &str, target: &str) -> DbResult<bool> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(start.to_string());
    let mut stmt = conn.prepare_cached(
        "SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id = ?1",
    )?;
    while let Some(node) = queue.pop_front() {
        if node == target {
            return Ok(true);
        }
        if !visited.insert(node.clone()) {
            continue;
        }
        for row in stmt.query_map(params![node], |r| r.get::<_, String>(0))? {
            queue.push_back(row?);
        }
    }
    Ok(false)
}

/// Returns `genre_id` plus all transitive descendant genre IDs in the DAG.
pub fn resolve_genre_descendants(db: &TwilightDb, genre_id: &str) -> DbResult<Vec<String>> {
    db.read(|conn| {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(genre_id.to_string());
        let mut stmt = conn.prepare_cached(
            "SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id = ?1",
        )?;
        while let Some(cur) = queue.pop_front() {
            if !visited.insert(cur.clone()) {
                continue;
            }
            out.push(cur.clone());
            for row in stmt.query_map(params![cur], |r| r.get::<_, String>(0))? {
                queue.push_back(row?);
            }
        }
        Ok(out)
    })
}

/// Records or accumulates listening progress into both `listening_track_stats` and `listening_daily_stats`.
#[allow(clippy::too_many_arguments)]
pub fn record_listening_event(
    db: &TwilightDb,
    stat_key: &str,
    title: &str,
    artist: &str,
    day_key: &str,
    delta_seconds: f64,
    delta_plays: i64,
    delta_skips: i64,
    delta_completions: i64,
    played_at_ms: i64,
    cover: Option<&str>,
    cover_source: Option<&str>,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO listening_track_stats(
                stat_key, title, artist, cover, cover_source, seconds, plays, skips, completions,
                first_played_at, last_played_at, source_ids_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, '[]', ?11)
             ON CONFLICT(stat_key) DO UPDATE SET
                title = COALESCE(NULLIF(excluded.title, ''), listening_track_stats.title),
                artist = COALESCE(NULLIF(excluded.artist, ''), listening_track_stats.artist),
                cover = COALESCE(excluded.cover, listening_track_stats.cover),
                cover_source = COALESCE(excluded.cover_source, listening_track_stats.cover_source),
                seconds = listening_track_stats.seconds + excluded.seconds,
                plays = listening_track_stats.plays + excluded.plays,
                skips = listening_track_stats.skips + excluded.skips,
                completions = listening_track_stats.completions + excluded.completions,
                first_played_at = CASE
                    WHEN listening_track_stats.first_played_at = 0 THEN excluded.first_played_at
                    ELSE MIN(listening_track_stats.first_played_at, excluded.first_played_at)
                END,
                last_played_at = MAX(listening_track_stats.last_played_at, excluded.last_played_at),
                updated_at = excluded.updated_at",
            params![
                stat_key,
                title,
                artist,
                cover,
                cover_source,
                delta_seconds.max(0.0),
                delta_plays.max(0),
                delta_skips.max(0),
                delta_completions.max(0),
                played_at_ms,
                now,
            ],
        )?;
        tx.execute(
            "INSERT INTO listening_daily_stats(day_key, stat_key, seconds, plays, skips, completions, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(day_key, stat_key) DO UPDATE SET
                seconds = listening_daily_stats.seconds + excluded.seconds,
                plays = listening_daily_stats.plays + excluded.plays,
                skips = listening_daily_stats.skips + excluded.skips,
                completions = listening_daily_stats.completions + excluded.completions,
                updated_at = excluded.updated_at",
            params![
                day_key,
                stat_key,
                delta_seconds.max(0.0),
                delta_plays.max(0),
                delta_skips.max(0),
                delta_completions.max(0),
                now,
            ],
        )?;
        Ok(())
    })
}

/// Summary preview of records that would be removed by clearing listening statistics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListeningClearPreview {
    pub day_count: usize,
    pub seconds: f64,
    pub track_count: usize,
    pub has_undated_tracks: bool,
}

/// Merges source IDs, updates `track_snapshot_json`, and updates local `tracks.{play_count, last_played_at}`.
pub fn update_listening_track_metadata(
    db: &TwilightDb,
    stat_key: &str,
    source: &str,
    track_id: &str,
    snapshot_json: Option<&str>,
    delta_plays: i64,
    played_at_ms: i64,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        if !track_id.trim().is_empty() {
            let existing: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT source_ids_json, CASE WHEN ?2 THEN track_snapshot_json END FROM listening_track_stats WHERE stat_key = ?1",
                    params![stat_key, snapshot_json.is_some() && !matches!(source, ""|"local"|"network"|"radio"|"podcast")],
                    |r| Ok((r.get(0)?,r.get(1)?)),
                )
                .optional()?;
            if let Some((raw, previous)) = existing {
                let mut entries: Vec<serde_json::Value> =
                    serde_json::from_str(&raw).unwrap_or_default();
                let src = if source.trim().is_empty() {
                    "local"
                } else {
                    source.trim()
                };
                entries.retain(|item| {
                    item.get("trackId").and_then(|v| v.as_str()) != Some(track_id)
                        && item.get("track_id").and_then(|v| v.as_str()) != Some(track_id)
                });
                entries.push(serde_json::json!({
                    "source": src,
                    "trackId": track_id,
                }));
                let merged_json = serde_json::to_string(&entries)?;
                let with_credits = previous.as_deref().zip(snapshot_json)
                    .and_then(|(old,new)|listening_snapshot::retain_credits(old,new,src,track_id));
                let snapshot_json = with_credits.as_deref().or(snapshot_json);
                tx.execute(
                    "UPDATE listening_track_stats
                     SET source_ids_json = ?2,
                         track_snapshot_json = COALESCE(?3, track_snapshot_json),
                         updated_at = ?4
                     WHERE stat_key = ?1",
                    params![stat_key, merged_json, snapshot_json, now],
                )?;
            }
        } else if let Some(snap) = snapshot_json {
            tx.execute(
                "UPDATE listening_track_stats
                 SET track_snapshot_json = COALESCE(?2, track_snapshot_json),
                     updated_at = ?3
                 WHERE stat_key = ?1",
                params![stat_key, snap, now],
            )?;
        }

        if source == "local" && !track_id.trim().is_empty() {
            tx.execute(
                "UPDATE tracks
                 SET play_count = play_count + MAX(0, ?1),
                     last_played_at = MAX(last_played_at, ?2)
                 WHERE id = ?3",
                params![delta_plays.max(0), played_at_ms.max(0), track_id],
            )?;
        }
        Ok(())
    })
}

/// Previews the number of days, seconds, and tracks affected by clearing listening stats.
pub fn preview_listening_stats_clear(
    db: &TwilightDb,
    start_day: Option<&str>,
    end_day: Option<&str>,
) -> DbResult<ListeningClearPreview> {
    db.read(|conn| preview_listening_stats_on(conn, start_day, end_day))
}

/// Read multiple preview scopes against one caller-owned SQLite snapshot.
pub fn preview_listening_stats_on(conn: &rusqlite::Connection, start_day: Option<&str>, end_day: Option<&str>) -> DbResult<ListeningClearPreview> {
        if start_day.is_none() && end_day.is_none() {
            let day_count: usize = conn.query_row(
                "SELECT COUNT(DISTINCT day_key) FROM listening_daily_stats WHERE seconds > 0.0 OR plays > 0",
                [],
                |r| r.get(0),
            )?;
            let (seconds, track_count): (f64, usize) = conn.query_row(
                "SELECT COALESCE(SUM(seconds), 0.0), COUNT(*)
                 FROM listening_track_stats
                 WHERE seconds > 0.0 OR plays > 0",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            return Ok(ListeningClearPreview {
                day_count,
                seconds,
                track_count,
                has_undated_tracks: false,
            });
        }

        let start = start_day.unwrap_or("0000-01-01");
        let end = end_day.unwrap_or("9999-12-31");
        let (day_count, seconds, track_count): (usize, f64, usize) = conn.query_row(
            "SELECT COUNT(DISTINCT day_key), COALESCE(SUM(seconds), 0.0), COUNT(DISTINCT stat_key)
             FROM listening_daily_stats
             WHERE day_key >= ?1 AND day_key <= ?2 AND (seconds > 0.0 OR plays > 0)",
            params![start, end],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let has_undated_tracks: bool = conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM listening_track_stats t
                WHERE t.seconds > COALESCE((SELECT SUM(d.seconds) FROM listening_daily_stats d WHERE d.stat_key = t.stat_key), 0.0) + 1e-6
                   OR t.plays > COALESCE((SELECT SUM(d.plays) FROM listening_daily_stats d WHERE d.stat_key = t.stat_key), 0)
            )",
            [],
            |r| r.get(0),
        )?;
        Ok(ListeningClearPreview {
            day_count,
            seconds,
            track_count,
            has_undated_tracks,
        })
}

/// Upserts a multi-version group and an associated source entry.
#[allow(clippy::too_many_arguments)]
pub fn upsert_version_group_source(
    db: &TwilightDb,
    group_id: &str,
    recording_key: &str,
    title: &str,
    artist: &str,
    source_key: &str,
    track_id: Option<&str>,
    source: &str,
    quality_score: f64,
    is_available: bool,
    metadata_json: &str,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO version_groups(group_id, recording_key, primary_source_key, selection_mode, title, artist, updated_at)
             VALUES (?1, ?2, ?3, 'auto', ?4, ?5, ?6)
             ON CONFLICT(recording_key) DO UPDATE SET
                title = COALESCE(NULLIF(excluded.title, ''), version_groups.title),
                artist = COALESCE(NULLIF(excluded.artist, ''), version_groups.artist),
                updated_at = excluded.updated_at",
            params![group_id, recording_key, source_key, title, artist, now],
        )?;
        let actual_gid: String = tx.query_row(
            "SELECT group_id FROM version_groups WHERE recording_key = ?1",
            params![recording_key],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO version_group_sources(group_id, source_key, track_id, source, quality_score, is_available, metadata_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(group_id, source_key) DO UPDATE SET
                track_id = COALESCE(excluded.track_id, version_group_sources.track_id),
                source = excluded.source,
                quality_score = excluded.quality_score,
                is_available = excluded.is_available,
                metadata_json = excluded.metadata_json,
                updated_at = excluded.updated_at",
            params![
                actual_gid,
                source_key,
                track_id,
                source,
                quality_score,
                i64::from(is_available),
                metadata_json,
                now,
            ],
        )?;
        Ok(())
    })
}

/// Upserts a per-track lyrics override (local file path, offset ms, format, or inline text).
pub fn upsert_lyrics_override(
    db: &TwilightDb,
    track_id: &str,
    lrc_path: Option<&str>,
    offset_ms: i64,
    format: &str,
    inline_text: Option<&str>,
) -> DbResult<()> {
    let now = now_epoch_ms();
    let norm_path = lrc_path.map(normalize_portable_library_path);
    db.write(|tx| {
        tx.execute(
            "INSERT INTO lyrics_overrides(track_id, lrc_path, offset_ms, format, inline_text, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(track_id) DO UPDATE SET
                lrc_path = excluded.lrc_path,
                offset_ms = excluded.offset_ms,
                format = excluded.format,
                inline_text = excluded.inline_text,
                updated_at = excluded.updated_at",
            params![track_id, norm_path, offset_ms, format, inline_text, now],
        )?;
        Ok(())
    })
}

/// Mirror manager edits without unlinking an independently associated lyric file.
pub fn update_managed_lyrics(db:&TwilightDb,track_id:&str,offset_ms:i64,inline_text:Option<&str>)->DbResult<()>{
    db.write(|tx|{
        tx.execute("INSERT INTO lyrics_overrides(track_id,offset_ms,format,inline_text,updated_at)
            VALUES (?1,?2,'lrc',?3,?4)
            ON CONFLICT(track_id) DO UPDATE SET offset_ms=excluded.offset_ms,
                inline_text=excluded.inline_text,updated_at=excluded.updated_at",
            params![track_id,offset_ms,inline_text,now_epoch_ms()])?;
        Ok(())
    })
}

/// Upserts a playback timestamp bookmark.
pub fn upsert_bookmark(
    db: &TwilightDb,
    id: &str,
    track_id: &str,
    title: &str,
    position_sec: f64,
    note: &str,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO bookmarks(id, track_id, title, position_sec, note, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                position_sec = excluded.position_sec,
                note = excluded.note,
                updated_at = excluded.updated_at",
            params![id, track_id, title, position_sec, note, now],
        )?;
        Ok(())
    })
}

/// Upserts a domain JSON document in `app_kv_domains` (`settings`, `radio_stations`,
/// `podcast_subscriptions`, `network_sources`, `playback_session`, `themes`, etc.).
pub fn upsert_app_kv_domain(
    db: &TwilightDb,
    domain: &str,
    revision: i64,
    payload_json: &str,
) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO app_kv_domains(domain, revision, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(domain) DO UPDATE SET
                revision = MAX(app_kv_domains.revision, excluded.revision),
                payload_json = excluded.payload_json,
                updated_at = excluded.updated_at",
            params![domain, revision, payload_json, now],
        )?;
        Ok(())
    })
}

/// Reads an `app_kv_domains` JSON payload.
pub fn get_app_kv_domain(db: &TwilightDb, domain: &str) -> DbResult<Option<(i64, String)>> {
    db.read(|conn| {
        conn.query_row(
            "SELECT revision, payload_json FROM app_kv_domains WHERE domain = ?1",
            params![domain],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(DbError::from)
    })
}
