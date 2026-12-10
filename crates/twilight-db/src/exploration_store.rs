//! Music exploration graph storage (`music_exploration_*` tables), F9 structured 12-role
//! track credits, and F6 `TrackSourcePicker` multi-source resolution.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::identity::library_artist_credits;
use crate::library::{bump_browse_revision_tx, get_browse_revision_conn, now_epoch_ms};
use crate::personal::build_target_key;
use crate::pool::TwilightDb;
use crate::search::normalize_search_text;

const DEFAULT_EXPLORATION_LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
#[serde(rename_all = "camelCase")]
pub enum ExplorationKind {
    #[default]
    Artist,
    Work,
    Performance,
    Recording,
    Release,
    Label,
    Place,
    Instrument,
}

impl ExplorationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Artist => "artist",
            Self::Work => "work",
            Self::Performance => "performance",
            Self::Recording => "recording",
            Self::Release => "release",
            Self::Label => "label",
            Self::Place => "place",
            Self::Instrument => "instrument",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "artist" | "person" => Self::Artist,
            "work" => Self::Work,
            "performance" => Self::Performance,
            "recording" | "track" => Self::Recording,
            "release" | "album" | "album_project" => Self::Release,
            "label" => Self::Label,
            "place" => Self::Place,
            "instrument" => Self::Instrument,
            _ => Self::Work,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationReference {
    pub provider: String,
    pub id_type: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationEntity {
    pub id: String,
    pub kind: ExplorationKind,
    pub target_key: String,
    pub title: String,
    pub subtitle: String,
    pub score: f64,
    pub metadata_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationItem {
    pub entity: ExplorationEntity,
    pub references: Vec<ExplorationReference>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
#[serde(rename_all = "camelCase")]
pub enum ExplorationRelationKind {
    #[default]
    Credits,
    Performances,
    Works,
    Collaborators,
    Releases,
    Related,
}

impl ExplorationRelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Credits => "credit",
            Self::Performances => "performances",
            Self::Works => "works",
            Self::Collaborators => "collaborators",
            Self::Releases => "releases",
            Self::Related => "related",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "credit" | "credits" => Self::Credits,
            "performance" | "performances" | "work_performance" | "performance_recording" => {
                Self::Performances
            }
            "work" | "works" | "work_recording" => Self::Works,
            "collaborator" | "collaborators" => Self::Collaborators,
            "release" | "releases" | "part" => Self::Releases,
            _ => Self::Related,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationRelation {
    pub source_id: String,
    pub target_id: String,
    pub kind: ExplorationRelationKind,
    pub role: String,
    pub target_title: String,
    pub target_subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationToken {
    pub metadata_revision: i64,
    pub library_revision: i64,
    pub item_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationState {
    pub token: ExplorationToken,
    pub ready: bool,
    pub last_sync_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationPage {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<ExplorationItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationDetail {
    pub item: Option<ExplorationItem>,
    pub relations: Vec<ExplorationRelation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExplorationRelationsPage {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<ExplorationRelation>,
}

/// 12 canonical credit roles in exact Electron `musicCreditsView.ts` display order.
pub const CANONICAL_CREDIT_ROLES: &[(&str, &str)] = &[
    ("primary_artist", "主要艺人"),
    ("vocal", "演唱"),
    ("composer", "作曲"),
    ("lyricist", "作词"),
    ("arranger", "编曲"),
    ("producer", "制作"),
    ("conductor", "指挥"),
    ("instrument", "演奏"),
    ("recording_engineer", "录音工程"),
    ("mix", "混音"),
    ("mastering", "母带"),
    ("other", "其他关系"),
];

pub fn normalize_credit_role(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "other";
    }
    let normalized = trimmed
        .to_lowercase()
        .replace(['-', ' '], "_");
    match normalized.as_str() {
        "primary" | "primary_artist" | "artist" | "main_artist" | "主要艺人" => "primary_artist",
        "vocal" | "vocals" | "vocalist" | "singer" | "performer" | "演唱" => "vocal",
        "composer" | "music" | "作曲" => "composer",
        "lyricist" | "lyrics" | "writer" | "作词" => "lyricist",
        "arranger" | "arrangement" | "编曲" => "arranger",
        "producer" | "production" | "制作" | "制作人" => "producer",
        "conductor" | "指挥" => "conductor",
        "instrument" | "instrumentalist" | "演奏" => "instrument",
        "recording_engineer" | "recording" | "engineer" | "sound_engineer" | "录音工程"
        | "录音师" => "recording_engineer",
        "mix" | "mixer" | "mixing" | "mixing_engineer" | "混音" => "mix",
        "mastering" | "mastering_engineer" | "母带" => "mastering",
        _ => "other",
    }
}

pub fn credit_role_label(role: &str) -> &'static str {
    let canonical = normalize_credit_role(role);
    CANONICAL_CREDIT_ROLES
        .iter()
        .find(|(key, _)| *key == canonical)
        .map_or("其他关系", |(_, label)| *label)
}

fn credit_role_order_index(role: &str) -> usize {
    let canonical = normalize_credit_role(role);
    CANONICAL_CREDIT_ROLES
        .iter()
        .position(|(key, _)| *key == canonical)
        .unwrap_or(CANONICAL_CREDIT_ROLES.len())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackCreditEntry {
    pub track_id: String,
    pub ord: i64,
    pub role: String,
    pub raw_role: String,
    pub artist_key: String,
    pub person_name: String,
    pub attributes: Vec<String>,
    pub provider: String,
    pub target_kind: String,
    pub target_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackSourceOption {
    pub source_id: String,
    pub track_id: String,
    pub provider: String,
    pub label: String,
    pub codec: String,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub bitrate: Option<i64>,
    pub duration_sec: f64,
    pub availability: String,
    pub is_current: bool,
    pub is_preferred: bool,
}

pub fn get_state(db: &TwilightDb) -> DbResult<ExplorationState> {
    db.read(|conn| {
        let item_count: usize = conn.query_row(
            "SELECT count(*) FROM music_exploration_items",
            [],
            |r| r.get::<_, usize>(0),
        )?;
        let last_sync_at: i64 = conn.query_row(
            "SELECT COALESCE(MAX(updated_at), 0) FROM music_exploration_items",
            [],
            |r| r.get(0),
        )?;
        let has_local_tracks: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks LIMIT 1)",
            [],
            |r| r.get(0),
        )?;
        Ok(ExplorationState {
            token: ExplorationToken {
                metadata_revision: get_browse_revision_conn(conn, "metadata")?,
                library_revision: get_browse_revision_conn(conn, "library")?,
                item_count,
            },
            ready: item_count > 0 || has_local_tracks,
            last_sync_at,
        })
    })
}

// =========================================================================
// Internal Entity & Reference Resolution Helpers
// =========================================================================

fn compute_artist_key(name: &str) -> String {
    let norm = normalize_search_text(name);
    if norm.is_empty() {
        format!("artist:{}", name.trim().to_lowercase())
    } else {
        format!("artist:{norm}")
    }
}

fn canonical_artist_id(artist_key: &str) -> String {
    if artist_key.starts_with("artist:") {
        artist_key.to_string()
    } else {
        format!("artist:{artist_key}")
    }
}

fn load_references_conn(conn: &Connection, entity_id: &str) -> DbResult<Vec<ExplorationReference>> {
    let mut stmt = conn.prepare_cached(
        "SELECT provider, id_type, value FROM music_exploration_refs
         WHERE entity_id = ?1
         ORDER BY provider ASC, id_type ASC, value ASC",
    )?;
    let refs = stmt
        .query_map(params![entity_id], |r| {
            Ok(ExplorationReference {
                provider: r.get(0)?,
                id_type: r.get(1)?,
                value: r.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(refs)
}

fn resolve_alias_conn(conn: &Connection, entity_id: &str) -> DbResult<String> {
    let aliased: Option<String> = conn
        .query_row(
            "SELECT canonical_key FROM music_exploration_aliases WHERE alias_key = ?1",
            params![entity_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(aliased.unwrap_or_else(|| entity_id.to_string()))
}

fn load_stored_item_conn(conn: &Connection, id: &str) -> DbResult<Option<ExplorationItem>> {
    let row: Option<(String, String, String, String, String, f64, String, i64)> = conn
        .query_row(
            "SELECT id, kind, target_key, title, subtitle, score, metadata_json, updated_at
             FROM music_exploration_items WHERE id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((id, kind, target_key, title, subtitle, score, metadata_json, updated_at)) = row else {
        return Ok(None);
    };
    let references = load_references_conn(conn, &id)?;
    Ok(Some(ExplorationItem {
        entity: ExplorationEntity {
            id,
            kind: ExplorationKind::parse(&kind),
            target_key,
            title,
            subtitle,
            score,
            metadata_json,
        },
        references,
        updated_at,
    }))
}

fn load_synthesized_item_conn(
    conn: &Connection,
    entity_id: &str,
) -> DbResult<Option<ExplorationItem>> {
    // 1. Artist via `artists` table (exact key or stripped `artist:` prefix)
    let stripped_artist = entity_id.strip_prefix("artist:");
    let artist_row: Option<(String, String, i64, i64, Option<String>, i64)> = conn
        .query_row(
            "SELECT artist_key, name, track_count, album_count, cover_ref, updated_at
             FROM artists
             WHERE artist_key = ?1 OR (?2 IS NOT NULL AND artist_key = ?2)
             LIMIT 1",
            params![entity_id, stripped_artist],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    if let Some((artist_key, name, track_count, album_count, cover_ref, updated_at)) = artist_row {
        let id = canonical_artist_id(&artist_key);
        let references = load_references_conn(conn, &id)?;
        return Ok(Some(ExplorationItem {
            entity: ExplorationEntity {
                id: id.clone(),
                kind: ExplorationKind::Artist,
                target_key: build_target_key("entity", "artist", &id),
                title: name,
                subtitle: format!("{track_count} 首曲目 · {album_count} 张专辑"),
                score: track_count as f64,
                metadata_json: json!({
                    "inLibrary": true,
                    "artistKey": artist_key,
                    "trackCount": track_count,
                    "albumCount": album_count,
                    "coverRef": cover_ref,
                })
                .to_string(),
            },
            references,
            updated_at,
        }));
    }

    // 1b. Artist referenced in `track_artist_credits` (e.g. composer/lyricist not in `artists` table)
    let credit_artist: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT artist_key, artist_name, COUNT(DISTINCT track_id)
             FROM track_artist_credits
             WHERE artist_key = ?1 OR (?2 IS NOT NULL AND artist_key = ?2)
             GROUP BY artist_key
             LIMIT 1",
            params![entity_id, stripped_artist],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((artist_key, name, track_count)) = credit_artist {
        let id = canonical_artist_id(&artist_key);
        let references = load_references_conn(conn, &id)?;
        return Ok(Some(ExplorationItem {
            entity: ExplorationEntity {
                id: id.clone(),
                kind: ExplorationKind::Artist,
                target_key: build_target_key("entity", "artist", &id),
                title: name,
                subtitle: format!("{track_count} 首参与曲目"),
                score: track_count as f64,
                metadata_json: json!({
                    "inLibrary": true,
                    "artistKey": artist_key,
                    "trackCount": track_count,
                })
                .to_string(),
            },
            references,
            updated_at: 0,
        }));
    }

    // 2. Recording via `tracks` table (`recording:<track_id>` or bare `<track_id>`)
    let track_id_candidate = entity_id.strip_prefix("recording:").unwrap_or(entity_id);
    let track_row: Option<(
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        f64,
        i64,
        Option<i64>,
        i64,
    )> = conn
        .query_row(
            "SELECT id, recording_key, title, artist, album, album_key, source, duration,
                    play_count, rating_steps, updated_at
             FROM tracks WHERE id = ?1 LIMIT 1",
            params![track_id_candidate],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            },
        )
        .optional()?;
    if let Some((
        tid,
        rec_key,
        title,
        artist,
        album,
        album_key,
        source,
        duration,
        play_count,
        rating_steps,
        updated_at,
    )) = track_row
    {
        let id = format!("recording:{tid}");
        let subtitle = match (artist.trim(), album.trim()) {
            ("", "") => String::new(),
            (a, "") => a.to_string(),
            ("", al) => al.to_string(),
            (a, al) => format!("{a} · {al}"),
        };
        let score = 1.0 + (play_count as f64 * 0.1) + (rating_steps.unwrap_or(0) as f64 * 0.5);
        let references = load_references_conn(conn, &id)?;
        return Ok(Some(ExplorationItem {
            entity: ExplorationEntity {
                id,
                kind: ExplorationKind::Recording,
                target_key: build_target_key("entity", "recording", &rec_key),
                title,
                subtitle,
                score,
                metadata_json: json!({
                    "inLibrary": true,
                    "trackId": tid,
                    "recordingKey": rec_key,
                    "artist": artist,
                    "album": album,
                    "albumKey": album_key,
                    "source": source,
                    "duration": duration,
                })
                .to_string(),
            },
            references,
            updated_at,
        }));
    }

    // 3. Release via `albums` table (`release:<album_key>` or bare `<album_key>`)
    let album_key_candidate = entity_id.strip_prefix("release:").unwrap_or(entity_id);
    let album_row: Option<(
        String,
        String,
        String,
        Option<i64>,
        i64,
        Option<String>,
        i64,
    )> = conn
        .query_row(
            "SELECT album_key, title, album_artist, release_year, track_count, cover_ref, updated_at
             FROM albums WHERE album_key = ?1 LIMIT 1",
            params![album_key_candidate],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    if let Some((album_key, title, album_artist, release_year, track_count, cover_ref, updated_at)) =
        album_row
    {
        let id = format!("release:{album_key}");
        let subtitle = if album_artist.trim().is_empty() {
            format!("{track_count} 首曲目")
        } else {
            format!("{} · {track_count} 首曲目", album_artist.trim())
        };
        let references = load_references_conn(conn, &id)?;
        return Ok(Some(ExplorationItem {
            entity: ExplorationEntity {
                id,
                kind: ExplorationKind::Release,
                target_key: build_target_key("entity", "release", &album_key),
                title,
                subtitle,
                score: track_count as f64,
                metadata_json: json!({
                    "inLibrary": true,
                    "albumKey": album_key,
                    "albumArtist": album_artist,
                    "releaseYear": release_year,
                    "trackCount": track_count,
                    "coverRef": cover_ref,
                })
                .to_string(),
            },
            references,
            updated_at,
        }));
    }

    // 4. Fallback to `catalog_entities`
    let cat_row: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT id, kind, title, artist FROM catalog_entities WHERE id = ?1 LIMIT 1",
            params![entity_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if let Some((cid, ckind, title, artist)) = cat_row {
        let references = load_references_conn(conn, &cid)?;
        return Ok(Some(ExplorationItem {
            entity: ExplorationEntity {
                id: cid.clone(),
                kind: ExplorationKind::parse(&ckind),
                target_key: build_target_key("entity", &ckind, &cid),
                title,
                subtitle: artist,
                score: 1.0,
                metadata_json: json!({ "inLibrary": false, "catalogEntity": true }).to_string(),
            },
            references,
            updated_at: 0,
        }));
    }

    Ok(None)
}

fn resolve_item_conn(conn: &Connection, entity_id: &str) -> DbResult<Option<ExplorationItem>> {
    let canonical = resolve_alias_conn(conn, entity_id.trim())?;
    if canonical.is_empty() {
        return Ok(None);
    }
    if let Some(item) = load_stored_item_conn(conn, &canonical)? {
        return Ok(Some(item));
    }
    load_synthesized_item_conn(conn, &canonical)
}

fn stored_item_in_library(conn: &Connection, item: &ExplorationItem) -> DbResult<bool> {
    if let Ok(val) = serde_json::from_str::<Value>(&item.entity.metadata_json)
        && val.get("inLibrary").and_then(Value::as_bool) == Some(true)
    {
        return Ok(true);
    }
    let id = &item.entity.id;
    let bare_track = id.strip_prefix("recording:").unwrap_or(id);
    let bare_album = id.strip_prefix("release:").unwrap_or(id);
    let exists_local: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM tracks WHERE id = ?1 OR recording_key = ?1
            UNION ALL
            SELECT 1 FROM albums WHERE album_key = ?2
            UNION ALL
            SELECT 1 FROM artists WHERE artist_key = ?3
            UNION ALL
            SELECT 1 FROM catalog_sources cs
            JOIN catalog_memberships cm ON cm.source_id = cs.id
            WHERE cs.recording_id = ?3 OR cs.release_id = ?3
        )",
        params![bare_track, bare_album, id],
        |r| r.get(0),
    )?;
    if exists_local {
        return Ok(true);
    }
    // Check if linked via performance/relations to a local recording.
    let linked_local: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM music_exploration_relations r
            JOIN tracks t ON r.to_id = t.id OR r.to_id = ('recording:' || t.id)
                         OR r.from_id = t.id OR r.from_id = ('recording:' || t.id)
            WHERE r.from_id = ?1 OR r.to_id = ?1
        )",
        params![id],
        |r| r.get(0),
    )?;
    Ok(linked_local)
}

pub fn query_entities(
    db: &TwilightDb,
    kind: Option<ExplorationKind>,
    query: &str,
    library_only: bool,
    offset: usize,
    limit: usize,
) -> DbResult<ExplorationPage> {
    let eff_limit = if limit == 0 {
        DEFAULT_EXPLORATION_LIMIT
    } else {
        limit
    };
    let needle = query.trim().to_lowercase();

    db.read(|conn| {
        let mut items: Vec<ExplorationItem> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut seen_target_keys: HashSet<String> = HashSet::new();

        // 1. Stored rows from `music_exploration_items` (take precedence on dedup).
        {
            let mut stmt = conn.prepare(
                "SELECT id, kind, target_key, title, subtitle, score, metadata_json, updated_at
                 FROM music_exploration_items
                 ORDER BY score DESC, title COLLATE NOCASE ASC, id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })?;
            for row in rows {
                let (id, raw_kind, target_key, title, subtitle, score, metadata_json, updated_at) =
                    row?;
                let parsed_kind = ExplorationKind::parse(&raw_kind);
                let references = load_references_conn(conn, &id)?;
                let item = ExplorationItem {
                    entity: ExplorationEntity {
                        id: id.clone(),
                        kind: parsed_kind,
                        target_key: target_key.clone(),
                        title,
                        subtitle,
                        score,
                        metadata_json,
                    },
                    references,
                    updated_at,
                };
                if library_only && !stored_item_in_library(conn, &item)? {
                    continue;
                }
                seen_ids.insert(id);
                if !target_key.is_empty() {
                    seen_target_keys.insert(target_key);
                }
                items.push(item);
            }
        }

        // 2. Synthesized local Artists (`artists`).
        if kind.is_none() || kind == Some(ExplorationKind::Artist) {
            let mut stmt = conn.prepare(
                "SELECT artist_key, name, track_count, album_count, cover_ref, updated_at
                 FROM artists ORDER BY track_count DESC, name COLLATE NOCASE ASC, artist_key ASC",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })? {
                let (artist_key, name, track_count, album_count, cover_ref, updated_at) = row?;
                let id = canonical_artist_id(&artist_key);
                let target_key = build_target_key("entity", "artist", &id);
                if seen_ids.contains(&id) || seen_target_keys.contains(&target_key) {
                    continue;
                }
                let references = load_references_conn(conn, &id)?;
                seen_ids.insert(id.clone());
                seen_target_keys.insert(target_key.clone());
                items.push(ExplorationItem {
                    entity: ExplorationEntity {
                        id,
                        kind: ExplorationKind::Artist,
                        target_key,
                        title: name,
                        subtitle: format!("{track_count} 首曲目 · {album_count} 张专辑"),
                        score: track_count as f64,
                        metadata_json: json!({
                            "inLibrary": true,
                            "artistKey": artist_key,
                            "trackCount": track_count,
                            "albumCount": album_count,
                            "coverRef": cover_ref,
                        })
                        .to_string(),
                    },
                    references,
                    updated_at,
                });
            }
        }

        // 3. Synthesized local Recordings (`tracks`).
        if kind.is_none() || kind == Some(ExplorationKind::Recording) {
            let mut stmt = conn.prepare(
                "SELECT id, recording_key, title, artist, album, album_key, source, duration,
                        play_count, rating_steps, updated_at
                 FROM tracks ORDER BY rowid_seq ASC",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, f64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, i64>(10)?,
                ))
            })? {
                let (
                    tid,
                    rec_key,
                    title,
                    artist,
                    album,
                    album_key,
                    source,
                    duration,
                    play_count,
                    rating_steps,
                    updated_at,
                ) = row?;
                let id = format!("recording:{tid}");
                let target_key = build_target_key("entity", "recording", &rec_key);
                if seen_ids.contains(&id)
                    || seen_ids.contains(&tid)
                    || seen_target_keys.contains(&target_key)
                {
                    continue;
                }
                let subtitle = match (artist.trim(), album.trim()) {
                    ("", "") => String::new(),
                    (a, "") => a.to_string(),
                    ("", al) => al.to_string(),
                    (a, al) => format!("{a} · {al}"),
                };
                let score =
                    1.0 + (play_count as f64 * 0.1) + (rating_steps.unwrap_or(0) as f64 * 0.5);
                let references = load_references_conn(conn, &id)?;
                seen_ids.insert(id.clone());
                seen_target_keys.insert(target_key.clone());
                items.push(ExplorationItem {
                    entity: ExplorationEntity {
                        id,
                        kind: ExplorationKind::Recording,
                        target_key,
                        title,
                        subtitle,
                        score,
                        metadata_json: json!({
                            "inLibrary": true,
                            "trackId": tid,
                            "recordingKey": rec_key,
                            "artist": artist,
                            "album": album,
                            "albumKey": album_key,
                            "source": source,
                            "duration": duration,
                        })
                        .to_string(),
                    },
                    references,
                    updated_at,
                });
            }
        }

        // 4. Synthesized local Releases (`albums`).
        if kind.is_none() || kind == Some(ExplorationKind::Release) {
            let mut stmt = conn.prepare(
                "SELECT album_key, title, album_artist, release_year, track_count, cover_ref, updated_at
                 FROM albums ORDER BY track_count DESC, title COLLATE NOCASE ASC, album_key ASC",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })? {
                let (album_key, title, album_artist, release_year, track_count, cover_ref, updated_at) =
                    row?;
                let id = format!("release:{album_key}");
                let target_key = build_target_key("entity", "release", &album_key);
                if seen_ids.contains(&id) || seen_target_keys.contains(&target_key) {
                    continue;
                }
                let subtitle = if album_artist.trim().is_empty() {
                    format!("{track_count} 首曲目")
                } else {
                    format!("{} · {track_count} 首曲目", album_artist.trim())
                };
                let references = load_references_conn(conn, &id)?;
                seen_ids.insert(id.clone());
                seen_target_keys.insert(target_key.clone());
                items.push(ExplorationItem {
                    entity: ExplorationEntity {
                        id,
                        kind: ExplorationKind::Release,
                        target_key,
                        title,
                        subtitle,
                        score: track_count as f64,
                        metadata_json: json!({
                            "inLibrary": true,
                            "albumKey": album_key,
                            "albumArtist": album_artist,
                            "releaseYear": release_year,
                            "trackCount": track_count,
                            "coverRef": cover_ref,
                        })
                        .to_string(),
                    },
                    references,
                    updated_at,
                });
            }
        }

        // Filter by kind and query string.
        items.retain(|item| {
            if let Some(wanted) = kind
                && item.entity.kind != wanted
            {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            item.entity.title.to_lowercase().contains(&needle)
                || item.entity.subtitle.to_lowercase().contains(&needle)
                || item.entity.id.to_lowercase().contains(&needle)
                || item.entity.target_key.to_lowercase().contains(&needle)
                || item
                    .references
                    .iter()
                    .any(|r| r.value.to_lowercase().contains(&needle))
        });

        items.sort_by(|a, b| {
            b.entity
                .score
                .total_cmp(&a.entity.score)
                .then_with(|| {
                    a.entity
                        .title
                        .to_lowercase()
                        .cmp(&b.entity.title.to_lowercase())
                })
                .then_with(|| a.entity.id.cmp(&b.entity.id))
        });

        let total = items.len();
        let start = offset.min(total);
        let end = start.saturating_add(eff_limit).min(total);
        Ok(ExplorationPage {
            total,
            offset,
            items: items[start..end].to_vec(),
        })
    })
}

fn resolve_peer_summary(conn: &Connection, peer_id: &str) -> DbResult<(String, String)> {
    if let Some(item) = resolve_item_conn(conn, peer_id)? {
        return Ok((item.entity.title, item.entity.subtitle));
    }
    Ok((peer_id.to_string(), String::new()))
}

fn collect_relations_for_entity_conn(
    conn: &Connection,
    resolved_id: &str,
    item: Option<&ExplorationItem>,
) -> DbResult<Vec<ExplorationRelation>> {
    let mut relations: Vec<ExplorationRelation> = Vec::new();
    let mut seen: HashSet<(String, String, ExplorationRelationKind, String)> = HashSet::new();

    let mut push_rel = |rel: ExplorationRelation| {
        let key = (
            rel.source_id.clone(),
            rel.target_id.clone(),
            rel.kind,
            rel.role.clone(),
        );
        if seen.insert(key) {
            relations.push(rel);
        }
    };

    // Candidate IDs that may appear in `music_exploration_relations` (e.g. both `recording:trk-1` and `trk-1`).
    let mut query_ids = vec![resolved_id.to_string()];
    if let Some(bare) = resolved_id.strip_prefix("recording:") {
        query_ids.push(bare.to_string());
    } else if let Some(bare) = resolved_id.strip_prefix("release:") {
        query_ids.push(bare.to_string());
    }
    let query_ids_json = serde_json::to_string(&query_ids)?;

    // 1. Explicit relations in `music_exploration_relations`.
    {
        let mut stmt = conn.prepare(
            "SELECT from_id, to_id, kind, payload
             FROM music_exploration_relations
             WHERE from_id IN (SELECT value FROM json_each(?1))
                OR to_id IN (SELECT value FROM json_each(?1))
             ORDER BY position ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![query_ids_json], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (from_id, to_id, raw_kind, payload_str) = row?;
            let payload: Value = serde_json::from_str(&payload_str).unwrap_or(Value::Null);
            let rel_kind = ExplorationRelationKind::parse(&raw_kind);
            let role = payload
                .get("role")
                .or_else(|| payload.pointer("/credit/role"))
                .and_then(Value::as_str)
                .unwrap_or(&raw_kind)
                .to_string();

            let is_outgoing = query_ids.iter().any(|q| q == &from_id);
            let source_id = if is_outgoing {
                resolved_id.to_string()
            } else {
                from_id.clone()
            };
            let target_id = if !is_outgoing && query_ids.iter().any(|q| q == &to_id) {
                resolved_id.to_string()
            } else {
                to_id.clone()
            };
            let peer_id = if source_id == resolved_id {
                target_id.as_str()
            } else {
                source_id.as_str()
            };
            let (resolved_title, resolved_sub) = resolve_peer_summary(conn, peer_id)?;
            let target_title = if resolved_title != peer_id {
                resolved_title
            } else {
                payload
                    .get("title")
                    .or_else(|| payload.get("personName"))
                    .and_then(Value::as_str)
                    .unwrap_or(&resolved_title)
                    .to_string()
            };
            let target_subtitle = if !resolved_sub.is_empty() {
                resolved_sub
            } else {
                payload
                    .get("subtitle")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };

            push_rel(ExplorationRelation {
                source_id,
                target_id,
                kind: rel_kind,
                role,
                target_title,
                target_subtitle,
            });
        }
    }

    // 2. Synthesized local relations based on entity kind.
    let kind = item.map(|i| i.entity.kind);
    match kind {
        Some(ExplorationKind::Artist) => {
            let stripped = resolved_id.strip_prefix("artist:").unwrap_or(resolved_id);
            let mut stmt = conn.prepare(
                "SELECT c.track_id, c.role, t.title, t.album, t.album_key
                 FROM track_artist_credits c
                 JOIN tracks t ON t.id = c.track_id
                 WHERE c.artist_key = ?1 OR c.artist_key = ?2
                 ORDER BY t.sort_title_blob ASC, c.ord ASC",
            )?;
            let mut album_keys: Vec<(String, String)> = Vec::new();
            let mut track_ids: Vec<String> = Vec::new();
            for row in stmt.query_map(params![resolved_id, stripped], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })? {
                let (tid, raw_role, title, album, album_key) = row?;
                track_ids.push(tid.clone());
                if !album_key.is_empty() {
                    album_keys.push((album_key, album.clone()));
                }
                push_rel(ExplorationRelation {
                    source_id: resolved_id.to_string(),
                    target_id: format!("recording:{tid}"),
                    kind: ExplorationRelationKind::Credits,
                    role: normalize_credit_role(&raw_role).to_string(),
                    target_title: title,
                    target_subtitle: album,
                });
            }

            // Releases associated with artist's tracks.
            for (akey, album_title) in album_keys {
                let target_id = format!("release:{akey}");
                let (t_title, t_sub) = resolve_peer_summary(conn, &target_id)?;
                push_rel(ExplorationRelation {
                    source_id: resolved_id.to_string(),
                    target_id,
                    kind: ExplorationRelationKind::Releases,
                    role: "primary_artist".to_string(),
                    target_title: if t_title.is_empty() {
                        album_title
                    } else {
                        t_title
                    },
                    target_subtitle: t_sub,
                });
            }

            // Co-credited collaborators on shared tracks.
            if !track_ids.is_empty() {
                let tids_json = serde_json::to_string(&track_ids)?;
                let mut collab_stmt = conn.prepare(
                    "SELECT DISTINCT c.artist_key, c.artist_name
                     FROM track_artist_credits c
                     WHERE c.track_id IN (SELECT value FROM json_each(?1))
                       AND c.artist_key <> ?2 AND c.artist_key <> ?3
                     ORDER BY c.artist_name COLLATE NOCASE ASC",
                )?;
                for row in collab_stmt.query_map(params![tids_json, resolved_id, stripped], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })? {
                    let (co_key, co_name) = row?;
                    let co_id = canonical_artist_id(&co_key);
                    push_rel(ExplorationRelation {
                        source_id: resolved_id.to_string(),
                        target_id: co_id,
                        kind: ExplorationRelationKind::Collaborators,
                        role: "collaborator".to_string(),
                        target_title: co_name,
                        target_subtitle: String::new(),
                    });
                }
            }
        }
        Some(ExplorationKind::Recording) => {
            let tid = resolved_id.strip_prefix("recording:").unwrap_or(resolved_id);
            let credits = list_track_credits_conn(conn, tid)?;
            for credit in credits {
                let artist_id = canonical_artist_id(&credit.artist_key);
                push_rel(ExplorationRelation {
                    source_id: artist_id,
                    target_id: resolved_id.to_string(),
                    kind: ExplorationRelationKind::Credits,
                    role: credit.role,
                    target_title: credit.person_name,
                    target_subtitle: credit.attributes.join(", "),
                });
            }
            if let Some((album_key, album_title)) = conn
                .query_row(
                    "SELECT album_key, album FROM tracks WHERE id = ?1",
                    params![tid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
                && !album_key.is_empty()
            {
                let release_id = format!("release:{album_key}");
                let (r_title, r_sub) = resolve_peer_summary(conn, &release_id)?;
                push_rel(ExplorationRelation {
                    source_id: resolved_id.to_string(),
                    target_id: release_id,
                    kind: ExplorationRelationKind::Releases,
                    role: "release".to_string(),
                    target_title: if r_title.is_empty() {
                        album_title
                    } else {
                        r_title
                    },
                    target_subtitle: r_sub,
                });
            }
        }
        Some(ExplorationKind::Release) => {
            let album_key = resolved_id.strip_prefix("release:").unwrap_or(resolved_id);
            let mut stmt = conn.prepare(
                "SELECT id, title, artist FROM tracks
                 WHERE album_key = ?1
                 ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, rowid_seq ASC",
            )?;
            let mut track_ids = Vec::new();
            for row in stmt.query_map(params![album_key], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (tid, title, artist) = row?;
                track_ids.push(tid.clone());
                push_rel(ExplorationRelation {
                    source_id: resolved_id.to_string(),
                    target_id: format!("recording:{tid}"),
                    kind: ExplorationRelationKind::Releases,
                    role: "track".to_string(),
                    target_title: title,
                    target_subtitle: artist,
                });
            }
            if !track_ids.is_empty() {
                let tids_json = serde_json::to_string(&track_ids)?;
                let mut artist_stmt = conn.prepare(
                    "SELECT DISTINCT c.artist_key, c.artist_name, c.role
                     FROM track_artist_credits c
                     WHERE c.track_id IN (SELECT value FROM json_each(?1))
                     ORDER BY c.ord ASC, c.artist_name COLLATE NOCASE ASC",
                )?;
                for row in artist_stmt.query_map(params![tids_json], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })? {
                    let (akey, aname, raw_role) = row?;
                    push_rel(ExplorationRelation {
                        source_id: canonical_artist_id(&akey),
                        target_id: resolved_id.to_string(),
                        kind: ExplorationRelationKind::Credits,
                        role: normalize_credit_role(&raw_role).to_string(),
                        target_title: aname,
                        target_subtitle: String::new(),
                    });
                }
            }
        }
        _ => {}
    }

    Ok(relations)
}

pub fn get_detail(db: &TwilightDb, entity_id: &str) -> DbResult<ExplorationDetail> {
    db.read(|conn| {
        let item = resolve_item_conn(conn, entity_id)?;
        let resolved_id = item
            .as_ref()
            .map(|i| i.entity.id.clone())
            .unwrap_or_else(|| entity_id.trim().to_string());
        if resolved_id.is_empty() {
            return Ok(ExplorationDetail::default());
        }
        let relations = collect_relations_for_entity_conn(conn, &resolved_id, item.as_ref())?;
        Ok(ExplorationDetail { item, relations })
    })
}

pub fn lookup_reference(
    db: &TwilightDb,
    provider: &str,
    id_type: &str,
    value: &str,
) -> DbResult<Option<ExplorationItem>> {
    let prov = provider.trim();
    let kind_type = id_type.trim();
    let val = value.trim();
    if prov.is_empty() || kind_type.is_empty() || val.is_empty() {
        return Ok(None);
    }
    db.read(|conn| {
        let direct: Option<String> = conn
            .query_row(
                "SELECT entity_id FROM music_exploration_refs
                 WHERE LOWER(provider) = LOWER(?1) AND LOWER(id_type) = LOWER(?2) AND value = ?3
                 LIMIT 1",
                params![prov, kind_type, val],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(entity_id) = direct {
            return resolve_item_conn(conn, &entity_id);
        }

        // Fallback to metadata_identity_refs -> confirmed link entity.
        let via_identity: Option<String> = conn
            .query_row(
                "SELECT l.entity_id
                 FROM metadata_identity_refs r
                 JOIN metadata_identity_links l ON l.target_id = r.target_id AND l.kind = r.kind AND l.state = 'confirmed'
                 WHERE LOWER(r.provider) = LOWER(?1) AND LOWER(r.id_type) = LOWER(?2) AND r.value = ?3
                 LIMIT 1",
                params![prov, kind_type, val],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(entity_id) = via_identity {
            return resolve_item_conn(conn, &entity_id);
        }
        Ok(None)
    })
}

pub fn list_relations(
    db: &TwilightDb,
    entity_id: &str,
    direction: &str,
    kind: Option<ExplorationRelationKind>,
    role_filter: Option<&str>,
    offset: usize,
    limit: usize,
) -> DbResult<ExplorationRelationsPage> {
    let eff_limit = if limit == 0 {
        DEFAULT_EXPLORATION_LIMIT
    } else {
        limit
    };
    let dir = direction.trim().to_ascii_lowercase();
    let role_want = role_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| (s.to_lowercase(), normalize_credit_role(s)));

    db.read(|conn| {
        let item = resolve_item_conn(conn, entity_id)?;
        let resolved_id = item
            .as_ref()
            .map(|i| i.entity.id.clone())
            .unwrap_or_else(|| entity_id.trim().to_string());
        if resolved_id.is_empty() {
            return Ok(ExplorationRelationsPage::default());
        }
        let mut rels = collect_relations_for_entity_conn(conn, &resolved_id, item.as_ref())?;
        rels.retain(|r| {
            let dir_ok = match dir.as_str() {
                "outgoing" => r.source_id == resolved_id,
                "incoming" => r.target_id == resolved_id,
                _ => r.source_id == resolved_id || r.target_id == resolved_id,
            };
            if !dir_ok {
                return false;
            }
            if let Some(k) = kind
                && r.kind != k
            {
                return false;
            }
            if let Some((ref raw_want, canonical_want)) = role_want {
                let raw_matches = r.role.to_lowercase() == *raw_want;
                let canonical_matches =
                    canonical_want != "other" && normalize_credit_role(&r.role) == canonical_want;
                if !raw_matches && !canonical_matches {
                    return false;
                }
            }
            true
        });

        let total = rels.len();
        let start = offset.min(total);
        let end = start.saturating_add(eff_limit).min(total);
        Ok(ExplorationRelationsPage {
            total,
            offset,
            items: rels[start..end].to_vec(),
        })
    })
}

pub fn list_participation(
    db: &TwilightDb,
    entity_id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<ExplorationPage> {
    let eff_limit = if limit == 0 {
        DEFAULT_EXPLORATION_LIMIT
    } else {
        limit
    };
    db.read(|conn| {
        let item = resolve_item_conn(conn, entity_id)?;
        let resolved_id = item
            .as_ref()
            .map(|i| i.entity.id.clone())
            .unwrap_or_else(|| entity_id.trim().to_string());
        if resolved_id.is_empty() {
            return Ok(ExplorationPage::default());
        }
        let rels = collect_relations_for_entity_conn(conn, &resolved_id, item.as_ref())?;
        let mut peer_ids: Vec<String> = Vec::new();
        let mut seen_peers: HashSet<String> = HashSet::new();

        for rel in rels {
            let peer = if rel.source_id == resolved_id {
                rel.target_id
            } else {
                rel.source_id
            };
            if peer != resolved_id && seen_peers.insert(peer.clone()) {
                peer_ids.push(peer);
            }
        }

        // If entity is a Work, also expand recordings through its linked performances.
        if item.as_ref().is_some_and(|i| i.entity.kind == ExplorationKind::Work) {
            let existing_peers = peer_ids.clone();
            for pid in existing_peers {
                let mut stmt = conn.prepare_cached(
                    "SELECT to_id FROM music_exploration_relations
                     WHERE from_id = ?1 AND kind = 'performance_recording'
                     ORDER BY position ASC",
                )?;
                for row in stmt.query_map(params![pid], |r| r.get::<_, String>(0))? {
                    let rec_id = row?;
                    if rec_id != resolved_id && seen_peers.insert(rec_id.clone()) {
                        peer_ids.push(rec_id);
                    }
                }
            }
        }

        let mut participants: Vec<ExplorationItem> = Vec::new();
        let mut seen_resolved: HashSet<String> = HashSet::new();
        for peer_id in peer_ids {
            if let Some(resolved_peer) = resolve_item_conn(conn, &peer_id)?
                && resolved_peer.entity.id != resolved_id
                && seen_resolved.insert(resolved_peer.entity.id.clone())
            {
                participants.push(resolved_peer);
            }
        }

        participants.sort_by(|a, b| {
            b.entity
                .score
                .total_cmp(&a.entity.score)
                .then_with(|| {
                    a.entity
                        .title
                        .to_lowercase()
                        .cmp(&b.entity.title.to_lowercase())
                })
                .then_with(|| a.entity.id.cmp(&b.entity.id))
        });

        let total = participants.len();
        let start = offset.min(total);
        let end = start.saturating_add(eff_limit).min(total);
        Ok(ExplorationPage {
            total,
            offset,
            items: participants[start..end].to_vec(),
        })
    })
}

pub fn save_performance(
    db: &TwilightDb,
    work_id: &str,
    performance_id: Option<&str>,
    title: &str,
    recording_ids: &[String],
) -> DbResult<ExplorationItem> {
    let trimmed_work = work_id.trim();
    if trimmed_work.is_empty() {
        return Err(DbError::invalid_arg("Performance work_id cannot be empty"));
    }
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Err(DbError::invalid_arg("Performance title cannot be empty"));
    }
    let perf_id = performance_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("performance:{}", Uuid::new_v4()));

    let now = now_epoch_ms();
    let set_id = format!("set:perf:{perf_id}");
    let set_key = format!("performance:{perf_id}");
    let target_key = build_target_key("entity", "performance", &perf_id);
    db.write(|tx| {
        // Inline graph editing and the older workbench share the same manual set.
        let canonical: Option<String> = tx.query_row("SELECT id FROM music_exploration_sets WHERE owner_id=?1 AND provider='twilight' AND set_key='manual-performance' AND origin='manual'",
            [&perf_id],|r|r.get(0)).optional()?;
        let mut seen_rec=HashSet::new();
        let clean_recordings:Vec<_>=recording_ids.iter().map(|r|r.trim()).filter(|r|!r.is_empty()&&(canonical.is_some()||seen_rec.insert(*r))).collect();
        let set_id=canonical.unwrap_or_else(||set_id.clone());
        let subtitle = format!("{} 个录音", clean_recordings.len());
        let score = clean_recordings.len() as f64;
        let metadata_json = json!({
            "subkind": "performance",
            "workId": trimmed_work,
            "recordingIds": clean_recordings,
            "inLibrary": true,
        })
        .to_string();
        tx.execute(
            "INSERT INTO music_exploration_items(
                id, kind, target_key, title, subtitle, score, metadata_json, updated_at
             ) VALUES (?1, 'performance', ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                subtitle = excluded.subtitle,
                score = excluded.score,
                metadata_json = excluded.metadata_json,
                updated_at = excluded.updated_at",
            params![
                perf_id,
                target_key,
                trimmed_title,
                subtitle,
                score,
                metadata_json,
                now
            ],
        )?;

        tx.execute(
            "INSERT INTO music_exploration_sets(id, owner_id, provider, set_key, revision, truncated, origin)
             VALUES (?1, ?2, 'local', ?3, 1, 0, 'manual')
             ON CONFLICT(id) DO UPDATE SET
                revision = music_exploration_sets.revision + 1",
            params![set_id, perf_id, set_key],
        )?;

        tx.execute(
            "DELETE FROM music_exploration_relations WHERE set_id = ?1",
            params![set_id],
        )?;

        let work_rel_id = format!("rel:wp:{perf_id}");
        let work_payload = json!({
            "role": "performance",
            "title": trimmed_title,
            "workId": trimmed_work,
        })
        .to_string();
        tx.execute(
            "INSERT INTO music_exploration_relations(id, set_id, from_id, to_id, kind, position, payload)
             VALUES (?1, ?2, ?3, ?4, 'work_performance', 0, ?5)",
            params![work_rel_id, set_id, trimmed_work, perf_id, work_payload],
        )?;

        for (pos, rec_id) in clean_recordings.iter().enumerate() {
            let rec_rel_id = format!("rel:pr:{perf_id}:{pos}");
            let rec_payload = json!({
                "role": "recording",
                "recordingId": rec_id,
                "workId": trimmed_work,
            })
            .to_string();
            tx.execute(
                "INSERT INTO music_exploration_relations(id, set_id, from_id, to_id, kind, position, payload)
                 VALUES (?1, ?2, ?3, ?4, 'performance_recording', ?5, ?6)",
                params![rec_rel_id, set_id, perf_id, rec_id, pos as i64, rec_payload],
            )?;
        }

        bump_browse_revision_tx(tx, "metadata", now)?;
        let references = load_references_conn(tx, &perf_id)?;
        Ok(ExplorationItem {
            entity: ExplorationEntity {
                id: perf_id,
                kind: ExplorationKind::Performance,
                target_key,
                title: trimmed_title.to_string(),
                subtitle,
                score,
                metadata_json,
            },
            references,
            updated_at: now,
        })
    })
}

pub fn delete_performance(db: &TwilightDb, performance_id: &str) -> DbResult<bool> {
    let trimmed = performance_id.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let set_id = format!("set:perf:{trimmed}");
    let now = now_epoch_ms();
    db.write(|tx| {
        let stored: Option<(String,String)> = tx.query_row("SELECT id,provider FROM music_exploration_sets WHERE owner_id=?1 AND origin='manual' AND ((provider='twilight' AND set_key='manual-performance') OR (provider='local' AND id=?2 AND set_key='performance:'||owner_id))",params![trimmed,set_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let Some((owned,provider))=stored else{return Ok(false)};
        tx.execute("DELETE FROM music_exploration_relations WHERE set_id=?1",[&owned])?;
        let deleted=tx.execute("DELETE FROM music_exploration_sets WHERE id=?1",[owned])?;
        // Canonical anchors remain addressable by personal references after a soft delete.
        // Legacy-only disposable records retain their original hard-delete behavior.
        let referenced:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM music_exploration_refs WHERE entity_id=?1 UNION ALL SELECT 1 FROM music_exploration_relations WHERE from_id=?1 OR to_id=?1)",[trimmed],|r|r.get(0))?;
        if provider=="twilight" || referenced {
            tx.execute("UPDATE music_exploration_items SET subtitle='',score=0,metadata_json=json_set(json_remove(metadata_json,'$.workId'),'$.recordingIds',json('[]'),'$.inLibrary',json('false')),updated_at=?2 WHERE id=?1 AND kind='performance'",params![trimmed,now])?;
        } else {
            tx.execute("DELETE FROM music_exploration_items WHERE id=?1 AND kind='performance'",[trimmed])?;
        }
        if deleted > 0 {
            bump_browse_revision_tx(tx, "metadata", now)?;
        }
        Ok(deleted > 0)
    })
}

// =========================================================================
// F9 Structured Track Credits (12 Canonical Roles)
// =========================================================================

fn read_extra_tags_map_conn(conn: &Connection, track_id: &str) -> DbResult<Map<String, Value>> {
    let raw: Option<Option<String>> = conn
        .query_row(
            "SELECT extra_tags_json FROM track_ext WHERE track_id = ?1",
            params![track_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(Some(json_str)) = raw else {
        return Ok(Map::new());
    };
    match serde_json::from_str::<Value>(&json_str) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Ok(Map::new()),
    }
}

fn extract_attr_map(extra_tags: &Map<String, Value>, key: &str) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    let Some(Value::Object(obj)) = extra_tags.get(key) else {
        return out;
    };
    for (k, v) in obj {
        if let Value::Array(arr) = v {
            let list: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if !list.is_empty() {
                out.insert(k.clone(), list);
            }
        }
    }
    out
}

fn extract_raw_role_map(extra_tags: &Map<String, Value>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(Value::Object(obj)) = extra_tags.get("creditRawRoles") else {
        return out;
    };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            out.insert(k.clone(), s.to_string());
        }
    }
    out
}

fn list_track_credits_conn(conn: &Connection, track_id: &str) -> DbResult<Vec<TrackCreditEntry>> {
    let track_meta: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT artist, composer, recording_key, source FROM tracks WHERE id = ?1",
            params![track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((track_artist, track_composer, recording_key, track_source)) = track_meta else {
        return Ok(Vec::new());
    };

    let extra_tags = read_extra_tags_map_conn(conn, track_id)?;
    let mut attr_map = extract_attr_map(&extra_tags, "m1bCreditsAttrs");
    for (k, v) in extract_attr_map(&extra_tags, "creditAttributes") {
        attr_map.insert(k, v);
    }
    let raw_role_map = extract_raw_role_map(&extra_tags);

    let mut entries: Vec<TrackCreditEntry> = Vec::new();
    let mut seen_keys: HashSet<(String, String, String)> = HashSet::new();

    // 1. Local credits from `track_artist_credits`.
    {
        let mut stmt = conn.prepare(
            "SELECT ord, artist_key, artist_name, role
             FROM track_artist_credits
             WHERE track_id = ?1
             ORDER BY ord ASC, role ASC",
        )?;
        for row in stmt.query_map(params![track_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            let (ord, artist_key, person_name, db_role) = row?;
            let canonical_role = normalize_credit_role(&db_role).to_string();
            let composite_canonical = format!("{ord}:{canonical_role}");
            let composite_db = format!("{ord}:{db_role}");
            let attributes = attr_map
                .get(&composite_canonical)
                .or_else(|| attr_map.get(&composite_db))
                .cloned()
                .unwrap_or_default();
            let raw_role = raw_role_map
                .get(&composite_canonical)
                .or_else(|| raw_role_map.get(&composite_db))
                .cloned()
                .unwrap_or(db_role);

            let dedup_key = (
                canonical_role.clone(),
                person_name.to_lowercase(),
                "local".to_string(),
            );
            seen_keys.insert(dedup_key);
            entries.push(TrackCreditEntry {
                track_id: track_id.to_string(),
                ord,
                role: canonical_role,
                raw_role,
                artist_key: artist_key.clone(),
                person_name,
                attributes,
                provider: "local".to_string(),
                target_kind: "artist".to_string(),
                target_id: canonical_artist_id(&artist_key),
            });
        }
    }

    // 2. External credit relations from `music_exploration_relations`.
    let mut rec_candidates = vec![
        track_id.to_string(),
        format!("recording:{track_id}"),
        recording_key,
    ];
    if let Some(cat_rec_id) = conn
        .query_row(
            "SELECT recording_id FROM catalog_sources WHERE provider = ?1 AND track_id = ?2 LIMIT 1",
            params![track_source, track_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        rec_candidates.push(cat_rec_id);
    }
    let rec_json = serde_json::to_string(&rec_candidates)?;
    {
        let mut stmt = conn.prepare(
            "SELECT r.from_id, r.to_id, r.position, r.payload, COALESCE(s.provider, 'external')
             FROM music_exploration_relations r
             LEFT JOIN music_exploration_sets s ON s.id = r.set_id
             WHERE r.kind = 'credit'
               AND (r.to_id IN (SELECT value FROM json_each(?1))
                    OR r.from_id IN (SELECT value FROM json_each(?1)))
             ORDER BY r.position ASC, r.id ASC",
        )?;
        for row in stmt.query_map(params![rec_json], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (from_id, to_id, pos, payload_str, set_provider) = row?;
            let payload: Value = serde_json::from_str(&payload_str).unwrap_or(Value::Null);
            let person_ref = if rec_candidates.iter().any(|c| c == &to_id) {
                from_id
            } else {
                to_id
            };
            let raw_role = payload
                .get("rawRole")
                .or_else(|| payload.get("role"))
                .or_else(|| payload.pointer("/credit/rawRole"))
                .or_else(|| payload.pointer("/credit/role"))
                .and_then(Value::as_str)
                .unwrap_or("other")
                .to_string();
            let canonical_role = normalize_credit_role(&raw_role).to_string();
            let person_name = payload
                .get("personName")
                .or_else(|| payload.get("name"))
                .or_else(|| payload.get("title"))
                .or_else(|| payload.pointer("/credit/personName"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    resolve_peer_summary(conn, &person_ref)
                        .map(|(t, _)| t)
                        .unwrap_or_else(|_| person_ref.clone())
                });
            let attributes: Vec<String> = payload
                .get("attributes")
                .or_else(|| payload.pointer("/credit/attributes"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let provider = payload
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or(&set_provider)
                .to_string();
            let target_kind = payload
                .get("targetKind")
                .and_then(Value::as_str)
                .unwrap_or("artist")
                .to_string();
            let target_id = payload
                .get("targetId")
                .and_then(Value::as_str)
                .unwrap_or(&person_ref)
                .to_string();

            let dedup_key = (
                canonical_role.clone(),
                person_name.to_lowercase(),
                provider.clone(),
            );
            if seen_keys.insert(dedup_key) {
                entries.push(TrackCreditEntry {
                    track_id: track_id.to_string(),
                    ord: pos,
                    role: canonical_role,
                    raw_role,
                    artist_key: compute_artist_key(&person_name),
                    person_name,
                    attributes,
                    provider,
                    target_kind,
                    target_id,
                });
            }
        }
    }

    // 3. Fallback synthesis when no explicit credits exist yet (and composer synthesis if unset).
    if entries.is_empty() && !track_artist.trim().is_empty() {
        for (idx, artist_name) in library_artist_credits(&track_artist).into_iter().enumerate() {
            let artist_key = compute_artist_key(&artist_name);
            entries.push(TrackCreditEntry {
                track_id: track_id.to_string(),
                ord: idx as i64,
                role: "primary_artist".to_string(),
                raw_role: "primary_artist".to_string(),
                artist_key: artist_key.clone(),
                person_name: artist_name,
                attributes: Vec::new(),
                provider: "local".to_string(),
                target_kind: "artist".to_string(),
                target_id: artist_key,
            });
        }
    }
    let composer_dismissed = extra_tags
        .get("creditComposerDismissed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !composer_dismissed
        && !track_composer.trim().is_empty()
        && !entries.iter().any(|e| e.role == "composer")
    {
        let base_ord = entries.iter().map(|e| e.ord).max().map_or(0, |m| m + 1);
        for (offset, composer_name) in library_artist_credits(&track_composer)
            .into_iter()
            .enumerate()
        {
            let artist_key = compute_artist_key(&composer_name);
            entries.push(TrackCreditEntry {
                track_id: track_id.to_string(),
                ord: base_ord + offset as i64,
                role: "composer".to_string(),
                raw_role: "composer".to_string(),
                artist_key: artist_key.clone(),
                person_name: composer_name,
                attributes: Vec::new(),
                provider: "local".to_string(),
                target_kind: "artist".to_string(),
                target_id: artist_key,
            });
        }
    }

    entries.sort_by(|a, b| {
        credit_role_order_index(&a.role)
            .cmp(&credit_role_order_index(&b.role))
            .then_with(|| a.ord.cmp(&b.ord))
            .then_with(|| a.person_name.to_lowercase().cmp(&b.person_name.to_lowercase()))
    });

    Ok(entries)
}

pub fn list_track_credits(db: &TwilightDb, track_id: &str) -> DbResult<Vec<TrackCreditEntry>> {
    db.read(|conn| list_track_credits_conn(conn, track_id))
}

pub fn save_track_credit(
    db: &TwilightDb,
    track_id: &str,
    role: &str,
    person_name: &str,
    attributes: &[String],
) -> DbResult<TrackCreditEntry> {
    let trimmed_track = track_id.trim();
    if trimmed_track.is_empty() {
        return Err(DbError::invalid_arg("Track ID cannot be empty"));
    }
    let trimmed_name = person_name.trim();
    if trimmed_name.is_empty() {
        return Err(DbError::invalid_arg("Credit person name cannot be empty"));
    }
    let canonical_role = normalize_credit_role(role);
    let raw_role = if role.trim().is_empty() {
        canonical_role.to_string()
    } else {
        role.trim().to_string()
    };
    let clean_attrs: Vec<String> = attributes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let artist_key = compute_artist_key(trimmed_name);
    let now = now_epoch_ms();

    db.write(|tx| {
        let track_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
            params![trimmed_track],
            |r| r.get(0),
        )?;
        if !track_exists {
            return Err(DbError::NotFound(format!("track {trimmed_track}")));
        }

        let next_ord: i64 = tx.query_row(
            "SELECT COALESCE(MAX(ord), -1) + 1 FROM track_artist_credits WHERE track_id = ?1",
            params![trimmed_track],
            |r| r.get(0),
        )?;

        tx.execute(
            "INSERT INTO track_artist_credits(track_id, ord, artist_key, artist_name, role)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                trimmed_track,
                next_ord,
                artist_key,
                trimmed_name,
                canonical_role
            ],
        )?;

        let mut extra_tags = read_extra_tags_map_conn(tx, trimmed_track)?;
        let composite_key = format!("{next_ord}:{canonical_role}");
        let mut dirty_extra = false;

        if !clean_attrs.is_empty() {
            let attr_entry = extra_tags
                .entry("creditAttributes".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !attr_entry.is_object() {
                *attr_entry = Value::Object(Map::new());
            }
            if let Some(obj) = attr_entry.as_object_mut() {
                obj.insert(composite_key.clone(), json!(clean_attrs));
            }
            dirty_extra = true;
        }
        if raw_role != canonical_role {
            let raw_entry = extra_tags
                .entry("creditRawRoles".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !raw_entry.is_object() {
                *raw_entry = Value::Object(Map::new());
            }
            if let Some(obj) = raw_entry.as_object_mut() {
                obj.insert(composite_key, Value::String(raw_role.clone()));
            }
            dirty_extra = true;
        }
        if canonical_role == "composer" && extra_tags.remove("creditComposerDismissed").is_some() {
            dirty_extra = true;
        }
        if dirty_extra {
            let encoded = serde_json::to_string(&Value::Object(extra_tags))?;
            tx.execute(
                "INSERT INTO track_ext(track_id, extra_tags_json) VALUES (?1, ?2)
                 ON CONFLICT(track_id) DO UPDATE SET extra_tags_json = excluded.extra_tags_json",
                params![trimmed_track, encoded],
            )?;
        }

        bump_browse_revision_tx(tx, "metadata", now)?;

        Ok(TrackCreditEntry {
            track_id: trimmed_track.to_string(),
            ord: next_ord,
            role: canonical_role.to_string(),
            raw_role,
            artist_key: artist_key.clone(),
            person_name: trimmed_name.to_string(),
            attributes: clean_attrs,
            provider: "local".to_string(),
            target_kind: "artist".to_string(),
            target_id: artist_key,
        })
    })
}

pub fn delete_track_credit(
    db: &TwilightDb,
    track_id: &str,
    ord: i64,
    role: &str,
) -> DbResult<bool> {
    let trimmed_track = track_id.trim();
    if trimmed_track.is_empty() {
        return Ok(false);
    }
    let canonical_role = normalize_credit_role(role);
    let raw_trimmed = role.trim();
    let now = now_epoch_ms();

    db.write(|tx| {
        let mut deleted = tx.execute(
            "DELETE FROM track_artist_credits WHERE track_id = ?1 AND ord = ?2 AND role = ?3",
            params![trimmed_track, ord, canonical_role],
        )?;
        if deleted == 0 && canonical_role == "primary_artist" {
            deleted = tx.execute(
                "DELETE FROM track_artist_credits WHERE track_id = ?1 AND ord = ?2 AND role = 'primary'",
                params![trimmed_track, ord],
            )?;
        }
        if deleted == 0 && !raw_trimmed.is_empty() && raw_trimmed != canonical_role {
            deleted = tx.execute(
                "DELETE FROM track_artist_credits WHERE track_id = ?1 AND ord = ?2 AND role = ?3",
                params![trimmed_track, ord, raw_trimmed],
            )?;
        }

        if deleted > 0 {
            let mut extra_tags = read_extra_tags_map_conn(tx, trimmed_track)?;
            let mut modified = false;
            let keys_to_remove = [
                format!("{ord}:{canonical_role}"),
                format!("{ord}:{raw_trimmed}"),
                format!("{ord}:primary"),
            ];
            for map_key in ["creditAttributes", "m1bCreditsAttrs", "creditRawRoles"] {
                if let Some(Value::Object(obj)) = extra_tags.get_mut(map_key) {
                    for k in &keys_to_remove {
                        if obj.remove(k).is_some() {
                            modified = true;
                        }
                    }
                }
            }
            if canonical_role == "composer" {
                let remaining_composers: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM track_artist_credits WHERE track_id = ?1 AND role = 'composer'",
                    params![trimmed_track],
                    |r| r.get(0),
                )?;
                if remaining_composers == 0 {
                    extra_tags.insert("creditComposerDismissed".to_string(), Value::Bool(true));
                    modified = true;
                }
            }
            if modified {
                let encoded = serde_json::to_string(&Value::Object(extra_tags))?;
                tx.execute(
                    "INSERT INTO track_ext(track_id, extra_tags_json) VALUES (?1, ?2)
                     ON CONFLICT(track_id) DO UPDATE SET extra_tags_json = excluded.extra_tags_json",
                    params![trimmed_track, encoded],
                )?;
            }
            bump_browse_revision_tx(tx, "metadata", now)?;
        }

        Ok(deleted > 0)
    })
}

// =========================================================================
// F6 TrackSourcePicker Backend Helper
// =========================================================================

fn format_provider_badge(provider: &str) -> String {
    match provider.trim().to_ascii_lowercase().as_str() {
        "" | "local" => "本地".to_string(),
        "ncm" | "netease" => "网易云音乐".to_string(),
        "qq" | "qqmusic" => "QQ音乐".to_string(),
        "webdav" => "WebDAV".to_string(),
        "subsonic" => "Subsonic".to_string(),
        other => other.to_uppercase(),
    }
}

fn format_source_label(
    provider: &str,
    codec: &str,
    sample_rate: Option<i64>,
    bit_depth: Option<i64>,
    bitrate: Option<i64>,
    fallback_name: &str,
) -> String {
    let badge = format_provider_badge(provider);
    let mut spec = String::new();
    let clean_codec = codec.trim();
    if !clean_codec.is_empty() {
        spec.push_str(&clean_codec.to_uppercase());
    }
    if let Some(sr) = sample_rate
        && sr > 0
    {
        let khz = if sr % 1000 == 0 {
            format!("{}kHz", sr / 1000)
        } else {
            format!("{:.1}kHz", sr as f64 / 1000.0)
        };
        if !spec.is_empty() {
            spec.push(' ');
        }
        spec.push_str(&khz);
        if let Some(bits) = bit_depth
            && bits > 0
        {
            spec.push_str(&format!("/{bits}-bit"));
        }
    } else if let Some(br) = bitrate
        && br > 0
    {
        if !spec.is_empty() {
            spec.push(' ');
        }
        spec.push_str(&format!("{br}kbps"));
    }

    if !spec.is_empty() {
        format!("{badge} · {spec}")
    } else if !fallback_name.trim().is_empty() {
        format!("{badge} · {}", fallback_name.trim())
    } else {
        badge
    }
}

struct LocalTrackSourceRow {
    id: String,
    file_key: String,
    source: String,
    recording_key: String,
    logical_track_key: String,
    codec: String,
    sample_rate: Option<i64>,
    bits_per_sample: Option<i64>,
    bitrate: Option<i64>,
    duration: f64,
    file_name: String,
    missing_since: Option<i64>,
}

fn load_local_track_source_row(
    conn: &Connection,
    track_id: &str,
) -> DbResult<Option<LocalTrackSourceRow>> {
    conn.query_row(
        "SELECT t.id, t.file_key, t.source, t.recording_key, t.logical_track_key,
                t.codec, t.sample_rate, t.bits_per_sample, t.bitrate, t.duration, t.file_name,
                pf.missing_since
         FROM tracks t
         LEFT JOIN physical_files pf ON pf.file_key = t.file_key
         WHERE t.id = ?1",
        params![track_id],
        |r| {
            Ok(LocalTrackSourceRow {
                id: r.get(0)?,
                file_key: r.get(1)?,
                source: r.get(2)?,
                recording_key: r.get(3)?,
                logical_track_key: r.get(4)?,
                codec: r.get(5)?,
                sample_rate: r.get(6)?,
                bits_per_sample: r.get(7)?,
                bitrate: r.get(8)?,
                duration: r.get(9)?,
                file_name: r.get(10)?,
                missing_since: r.get(11)?,
            })
        },
    )
    .optional()
    .map_err(DbError::from)
}

fn option_from_local_row(
    row: &LocalTrackSourceRow,
    source_id: String,
    is_current: bool,
    is_preferred: bool,
) -> TrackSourceOption {
    let provider = if row.source.trim().is_empty() {
        "local".to_string()
    } else {
        row.source.clone()
    };
    let availability = if row.missing_since.is_some() {
        "missing".to_string()
    } else {
        "available".to_string()
    };
    let label = format_source_label(
        &provider,
        &row.codec,
        row.sample_rate,
        row.bits_per_sample,
        row.bitrate,
        &row.file_name,
    );
    TrackSourceOption {
        source_id,
        track_id: row.id.clone(),
        provider,
        label,
        codec: row.codec.clone(),
        sample_rate: row.sample_rate,
        bit_depth: row.bits_per_sample,
        bitrate: row.bitrate,
        duration_sec: row.duration,
        availability,
        is_current,
        is_preferred,
    }
}

fn merge_source_option(
    options: &mut Vec<TrackSourceOption>,
    index_by_key: &mut HashMap<String, (usize, bool)>,
    opt: TrackSourceOption,
    canonical_source_id: bool,
) {
    let dedup_key = if !opt.track_id.is_empty() {
        format!("track:{}", opt.track_id)
    } else {
        format!("src:{}", opt.source_id)
    };
    if let Some((idx, has_canonical)) = index_by_key.get_mut(&dedup_key) {
        let existing = &mut options[*idx];
        if canonical_source_id && !*has_canonical && !opt.source_id.is_empty() {
            existing.source_id = opt.source_id;
            *has_canonical = true;
        }
        existing.is_current |= opt.is_current;
        existing.is_preferred |= opt.is_preferred;
        if existing.codec.is_empty() && !opt.codec.is_empty() {
            existing.codec = opt.codec;
        }
        if existing.sample_rate.is_none() {
            existing.sample_rate = opt.sample_rate;
        }
        if existing.bit_depth.is_none() {
            existing.bit_depth = opt.bit_depth;
        }
        if existing.bitrate.is_none() {
            existing.bitrate = opt.bitrate;
        }
        if existing.duration_sec <= 0.0 && opt.duration_sec > 0.0 {
            existing.duration_sec = opt.duration_sec;
        }
    } else {
        let idx = options.len();
        index_by_key.insert(
            dedup_key,
            (idx, canonical_source_id && !opt.source_id.is_empty()),
        );
        options.push(opt);
    }
}

pub fn list_track_sources(db: &TwilightDb, track_id: &str) -> DbResult<Vec<TrackSourceOption>> {
    let trimmed = track_id.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    db.read(|conn| {
        let Some(current) = load_local_track_source_row(conn, trimmed)? else {
            return Ok(Vec::new());
        };
        let current_provider = if current.source.trim().is_empty() {
            "local"
        } else {
            current.source.as_str()
        };

        let mut options: Vec<TrackSourceOption> = Vec::new();
        let mut index_by_key: HashMap<String, (usize, bool)> = HashMap::new();

        // 1. Always include the track's own source first.
        let own_source_id = if !current.file_key.is_empty() {
            current.file_key.clone()
        } else {
            current.id.clone()
        };
        merge_source_option(
            &mut options,
            &mut index_by_key,
            option_from_local_row(&current, own_source_id, true, false),
            false,
        );

        // 2. Sibling local tracks sharing recording_key or logical_track_key.
        if !current.recording_key.is_empty() || !current.logical_track_key.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT t.id, t.file_key, t.source, t.recording_key, t.logical_track_key,
                        t.codec, t.sample_rate, t.bits_per_sample, t.bitrate, t.duration, t.file_name,
                        pf.missing_since
                 FROM tracks t
                 LEFT JOIN physical_files pf ON pf.file_key = t.file_key
                 WHERE t.id <> ?1
                   AND ((?2 <> '' AND t.recording_key = ?2)
                        OR (?3 <> '' AND t.logical_track_key = ?3))
                 ORDER BY t.rowid_seq ASC",
            )?;
            let rows = stmt.query_map(
                params![trimmed, current.recording_key, current.logical_track_key],
                |r| {
                    Ok(LocalTrackSourceRow {
                        id: r.get(0)?,
                        file_key: r.get(1)?,
                        source: r.get(2)?,
                        recording_key: r.get(3)?,
                        logical_track_key: r.get(4)?,
                        codec: r.get(5)?,
                        sample_rate: r.get(6)?,
                        bits_per_sample: r.get(7)?,
                        bitrate: r.get(8)?,
                        duration: r.get(9)?,
                        file_name: r.get(10)?,
                        missing_since: r.get(11)?,
                    })
                },
            )?;
            for row in rows {
                let sib = row?;
                let sid = if !sib.file_key.is_empty() {
                    sib.file_key.clone()
                } else {
                    sib.id.clone()
                };
                merge_source_option(
                    &mut options,
                    &mut index_by_key,
                    option_from_local_row(&sib, sid, false, false),
                    false,
                );
            }
        }

        // 3. Sources linked via `version_groups` / `version_group_sources`.
        {
            let mut stmt = conn.prepare(
                "SELECT vgs.source_key, vgs.track_id, vgs.source, vgs.is_available,
                        vgs.metadata_json, vg.primary_source_key
                 FROM version_groups vg
                 JOIN version_group_sources vgs ON vgs.group_id = vg.group_id
                 WHERE (?1 <> '' AND vg.recording_key = ?1)
                    OR vg.group_id IN (
                        SELECT group_id FROM version_group_sources WHERE track_id = ?2
                    )
                 ORDER BY vgs.quality_score DESC, vgs.source_key ASC",
            )?;
            for row in stmt.query_map(params![current.recording_key, trimmed], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? != 0,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })? {
                let (source_key, opt_tid, provider, is_avail, meta_json, primary_key) = row?;
                let is_preferred = primary_key.as_deref() == Some(source_key.as_str());
                let is_current = opt_tid.as_deref() == Some(trimmed);
                if let Some(ref tid) = opt_tid
                    && let Some(local_row) = load_local_track_source_row(conn, tid)?
                {
                    let mut opt =
                        option_from_local_row(&local_row, source_key, is_current, is_preferred);
                    if !is_avail {
                        opt.availability = "missing".to_string();
                    }
                    merge_source_option(&mut options, &mut index_by_key, opt, true);
                    continue;
                }

                let meta: Value = serde_json::from_str(&meta_json).unwrap_or(Value::Null);
                let codec = meta
                    .get("codec")
                    .or_else(|| meta.get("format"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sample_rate = meta.get("sampleRate").and_then(Value::as_i64);
                let bit_depth = meta
                    .get("bitDepth")
                    .or_else(|| meta.get("bitsPerSample"))
                    .and_then(Value::as_i64);
                let bitrate = meta.get("bitrate").and_then(Value::as_i64);
                let duration_sec = meta
                    .get("duration")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let fallback_name = meta
                    .get("title")
                    .or_else(|| meta.get("label"))
                    .and_then(Value::as_str)
                    .unwrap_or(&source_key);
                let label = format_source_label(
                    &provider,
                    &codec,
                    sample_rate,
                    bit_depth,
                    bitrate,
                    fallback_name,
                );
                merge_source_option(
                    &mut options,
                    &mut index_by_key,
                    TrackSourceOption {
                        source_id: source_key,
                        track_id: opt_tid.unwrap_or_default(),
                        provider,
                        label,
                        codec,
                        sample_rate,
                        bit_depth,
                        bitrate,
                        duration_sec,
                        availability: if is_avail {
                            "available".to_string()
                        } else {
                            "missing".to_string()
                        },
                        is_current,
                        is_preferred,
                    },
                    true,
                );
            }
        }

        // 4. Sources linked via `catalog_sources` / `catalog_native_bindings`.
        {
            let mut stmt = conn.prepare(
                "SELECT b2.id, b2.source_key, b2.provider, b2.track_id, b2.payload,
                        b2.availability, b2.preferred_recording
                 FROM catalog_native_bindings b1
                 JOIN catalog_native_bindings b2 ON b2.recording = b1.recording
                 WHERE b1.track_id = ?1
                   AND b1.provider = ?2
                 ORDER BY b2.preferred_recording DESC, b2.id ASC",
            )?;
            for row in stmt.query_map(params![trimmed, current_provider], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)? != 0,
                ))
            })? {
                let (cs_id, source_key, provider, cs_track_id, payload_str, availability, preferred) =
                    row?;
                let is_current = cs_track_id == trimmed;
                if let Some(local_row) = load_local_track_source_row(conn, &cs_track_id)? {
                    let mut opt =
                        option_from_local_row(&local_row, cs_id, is_current, preferred);
                    if availability == "missing" {
                        opt.availability = "missing".to_string();
                    }
                    merge_source_option(&mut options, &mut index_by_key, opt, true);
                    continue;
                }
                let payload: Value = serde_json::from_str(&payload_str).unwrap_or(Value::Null);
                let codec = payload
                    .get("codec")
                    .or_else(|| payload.get("format"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sample_rate = payload.get("sampleRate").and_then(Value::as_i64);
                let bit_depth = payload
                    .get("bitDepth")
                    .or_else(|| payload.get("bitsPerSample"))
                    .and_then(Value::as_i64);
                let bitrate = payload.get("bitrate").and_then(Value::as_i64);
                let duration_sec = payload
                    .get("duration")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let fallback = payload
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(&source_key);
                let label = format_source_label(
                    &provider,
                    &codec,
                    sample_rate,
                    bit_depth,
                    bitrate,
                    fallback,
                );
                let norm_avail = if availability == "indexed" {
                    "available".to_string()
                } else {
                    availability
                };
                merge_source_option(
                    &mut options,
                    &mut index_by_key,
                    TrackSourceOption {
                        source_id: cs_id,
                        track_id: cs_track_id,
                        provider,
                        label,
                        codec,
                        sample_rate,
                        bit_depth,
                        bitrate,
                        duration_sec,
                        availability: norm_avail,
                        is_current,
                        is_preferred: preferred,
                    },
                    true,
                );
            }
        }

        options.sort_by(|a, b| {
            b.is_current
                .cmp(&a.is_current)
                .then_with(|| b.is_preferred.cmp(&a.is_preferred))
                .then_with(|| {
                    (b.availability == "available").cmp(&(a.availability == "available"))
                })
                .then_with(|| b.sample_rate.unwrap_or(0).cmp(&a.sample_rate.unwrap_or(0)))
                .then_with(|| b.bit_depth.unwrap_or(0).cmp(&a.bit_depth.unwrap_or(0)))
                .then_with(|| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)))
                .then_with(|| a.source_id.cmp(&b.source_id))
        });

        Ok(options)
    })
}
