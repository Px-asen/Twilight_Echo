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
            "INSERT INTO personal_rating_history(target_key, steps, changed_at, source) VALUES (?1, ?2, ?3, ?4)",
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

fn extract_target_entity_id(target_key: &str) -> Option<String> {
    let arr: Vec<String> = serde_json::from_str(target_key).ok()?;
    arr.get(2).cloned()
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
                    tx.execute(
                        "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, added_at)
                         VALUES (?1, ?2, ?3, ?4, 'local', '', '', ?5)",
                        params![pl_id, next_pos, Uuid::new_v4().to_string(), id, now],
                    )?;
                }
            } else {
                tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2",
                    params![pl_id, id],
                )?;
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
    /// Aggregate rule JSON payload when `kind == "aggregate"`.
    pub aggregate_rule_json: Option<String>,
    /// External file path if imported (`.m3u8`, `.xspf`, etc.).
    pub external_source_path: Option<String>,
    /// Optimistic revision.
    pub revision: i64,
    /// Number of items currently in playlist.
    pub item_count: i64,
    /// Updated timestamp.
    pub updated_at: i64,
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

/// Lists all playlists ordered by `is_favorites_backing DESC, updated_at DESC`.
pub fn list_playlists(db: &TwilightDb) -> DbResult<Vec<PlaylistRecord>> {
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.name, p.kind, p.description, p.cover_ref, p.is_favorites_backing,
                    p.aggregate_rule_json, p.external_source_path, p.revision,
                    (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id), p.updated_at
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
            "SELECT playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at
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

/// Seeds the 16 built-in music genre nodes if not already present.
pub fn seed_builtin_genres(db: &TwilightDb) -> DbResult<()> {
    let builtins = [
        ("rock", "Rock"),
        ("pop", "Pop"),
        ("jazz", "Jazz"),
        ("classical", "Classical"),
        ("electronic", "Electronic"),
        ("hip-hop", "Hip-Hop"),
        ("rnb", "R&B"),
        ("folk", "Folk"),
        ("metal", "Metal"),
        ("ambient", "Ambient"),
        ("blues", "Blues"),
        ("soundtrack", "Soundtrack"),
        ("acg", "ACG"),
        ("indie", "Indie"),
        ("soul", "Soul"),
        ("funk", "Funk"),
    ];
    let now = now_epoch_ms();
    db.write(|tx| {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO music_genres(id, slug, name, is_builtin, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, '', ?4, ?4)",
        )?;
        for (slug, name) in builtins {
            stmt.execute(params![format!("genre:{slug}"), slug, name, now])?;
        }
        Ok(())
    })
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
        tx.execute(
            "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
            params![parent_genre_id, child_genre_id],
        )?;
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
