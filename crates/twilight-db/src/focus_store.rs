//! Focus boolean filter AST, saved presets, optimistic concurrency storage (`personal_focus_presets`),
//! recursive SQLite query evaluation, and facet aggregation.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::{DbError, DbResult};
use crate::genre_alias_index::{GenreAliases, matching_raw};
use crate::genre_store::{
    normalize_genre_token,
    resolve_genre_match_scope_conn,
};
use crate::identity::split_genre_values;
use crate::library::{bump_browse_revision_tx, get_browse_revision_conn, now_epoch_ms};
use crate::personal::{build_target_key, focus_random_rank};
use crate::pool::TwilightDb;

const DEFAULT_FOCUS_LIMIT: usize = 200;
const MAX_FACET_BUCKETS: usize = 50;
const MS_PER_DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FocusEntityKind {
    #[default]
    Recording,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FocusScope {
    #[default]
    Library,
    Catalog,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusNumberFilter {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusSourceFilter {
    pub kind: Option<String>,
    pub source_id: Option<String>,
    pub provider: Option<String>,
    pub availability: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FocusNode {
    All {
        children: Vec<FocusNode>,
    },
    Any {
        children: Vec<FocusNode>,
    },
    Not {
        child: Box<FocusNode>,
    },
    Genre {
        genre_id: String,
    },
    Source {
        filter: FocusSourceFilter,
    },
    Rating {
        min_steps: Option<i64>,
        max_steps: Option<i64>,
    },
    Tag {
        tag_id: String,
    },
    Year {
        min: Option<i32>,
        max: Option<i32>,
    },
    Preference {
        state: String,
    },
    AutomaticPlaybackBlocked {
        blocked: bool,
    },
    LastPlayed {
        days: u32,
    },
    NotPlayedWithinDays {
        days: u32,
    },
    Classification {
        dimension: String,
        value: String,
    },
    Text {
        query: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FocusSortField {
    #[default]
    Relevance,
    Title,
    AddedAt,
    LastPlayed,
    Rating,
    Random,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusQuery {
    pub entity_kind: FocusEntityKind,
    pub scope: FocusScope,
    pub root: Option<FocusNode>,
    pub sort: FocusSortField,
    pub sort_desc: bool,
    pub random_seed: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusToken {
    pub focus_revision: i64,
    pub library_revision: i64,
    pub metadata_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusSavedPreset {
    pub id: String,
    pub name: String,
    pub normalized_name: String,
    pub description: String,
    pub ast_json: String,
    pub sort_order: i64,
    pub is_pinned: bool,
    pub name_revision: i64,
    pub query_revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusPageItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub rating_steps: Option<i64>,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusPage {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<FocusPageItem>,
    pub token: FocusToken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusFacetBucket {
    pub key: String,
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusFacetsPage {
    pub genres: Vec<FocusFacetBucket>,
    pub tags: Vec<FocusFacetBucket>,
    pub providers: Vec<FocusFacetBucket>,
    pub years: Vec<FocusFacetBucket>,
}

pub fn normalize_focus_name(name: &str) -> String {
    name.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn focus_token_conn(conn: &Connection) -> DbResult<FocusToken> {
    Ok(FocusToken {
        focus_revision: get_browse_revision_conn(conn, "focus")?,
        library_revision: get_browse_revision_conn(conn, "library")?,
        metadata_revision: get_browse_revision_conn(conn, "metadata")?,
    })
}

pub fn get_focus_state(db: &TwilightDb) -> DbResult<FocusToken> {
    db.read(focus_token_conn)
}

pub fn list_presets(db: &TwilightDb) -> DbResult<Vec<FocusSavedPreset>> {
    db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, normalized_name, description, ast_json, sort_order, is_pinned,
                    name_revision, query_revision, created_at, updated_at
             FROM personal_focus_presets
             ORDER BY is_pinned DESC, sort_order ASC, updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FocusSavedPreset {
                id: r.get(0)?,
                name: r.get(1)?,
                normalized_name: r.get(2)?,
                description: r.get(3)?,
                ast_json: r.get(4)?,
                sort_order: r.get(5)?,
                is_pinned: r.get::<_, i64>(6)? != 0,
                name_revision: r.get(7)?,
                query_revision: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn save_preset_checked(
    db: &TwilightDb,
    id: &str,
    name: &str,
    description: &str,
    ast_json: &str,
    sort_order: i64,
    is_pinned: bool,
    expected_query_revision: Option<i64>,
) -> DbResult<FocusSavedPreset> {
    let trimmed_id = id.trim();
    if trimmed_id.is_empty() {
        return Err(DbError::invalid_arg("Focus preset id cannot be empty"));
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(DbError::invalid_arg("Focus preset name cannot be empty"));
    }
    serde_json::from_str::<serde_json::Value>(ast_json)
        .map_err(|err| DbError::invalid_arg(format!("Invalid focus AST JSON: {err}")))?;
    let norm = normalize_focus_name(trimmed);
    let now = now_epoch_ms();
    db.write(|tx| {
        let duplicate: Option<String> = tx
            .query_row(
                "SELECT id FROM personal_focus_presets WHERE normalized_name = ?1 AND id <> ?2 LIMIT 1",
                params![norm, trimmed_id],
                |r| r.get(0),
            )
            .optional()?;
        if duplicate.is_some() {
            return Err(DbError::invalid_arg("Focus preset name already exists"));
        }

        let current_row: Option<(String, String, i64, i64, i64)> = tx
            .query_row(
                "SELECT name, normalized_name, name_revision, query_revision, created_at
                 FROM personal_focus_presets WHERE id = ?1",
                params![trimmed_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;

        if let Some(expected) = expected_query_revision {
            let actual = current_row.as_ref().map_or(0, |(_, _, _, q, _)| *q);
            if expected != actual {
                return Err(DbError::StaleRevision { expected, actual });
            }
        }

        let (name_rev, query_rev, created_at) = match current_row {
            Some((prev_name, prev_norm, n, q, c)) => {
                let next_name_rev = if prev_name != trimmed || prev_norm != norm {
                    n + 1
                } else {
                    n
                };
                (next_name_rev, q + 1, c)
            }
            None => (1, 1, now),
        };

        tx.execute(
            "INSERT INTO personal_focus_presets(
                id, name, normalized_name, description, ast_json, sort_order, is_pinned,
                name_revision, query_revision, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                normalized_name = excluded.normalized_name,
                description = excluded.description,
                ast_json = excluded.ast_json,
                sort_order = excluded.sort_order,
                is_pinned = excluded.is_pinned,
                name_revision = excluded.name_revision,
                query_revision = excluded.query_revision,
                updated_at = excluded.updated_at",
            params![
                trimmed_id,
                trimmed,
                norm,
                description,
                ast_json,
                sort_order,
                i64::from(is_pinned),
                name_rev,
                query_rev,
                created_at,
                now,
            ],
        )?;
        bump_browse_revision_tx(tx, "focus", now)?;

        Ok(FocusSavedPreset {
            id: trimmed_id.to_string(),
            name: trimmed.to_string(),
            normalized_name: norm,
            description: description.to_string(),
            ast_json: ast_json.to_string(),
            sort_order,
            is_pinned,
            name_revision: name_rev,
            query_revision: query_rev,
            created_at,
            updated_at: now,
        })
    })
}

pub fn rename_preset(
    db: &TwilightDb,
    id: &str,
    new_name: &str,
    expected_name_revision: i64,
) -> DbResult<FocusSavedPreset> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(DbError::invalid_arg("Focus preset name cannot be empty"));
    }
    let norm = normalize_focus_name(trimmed);
    let now = now_epoch_ms();
    db.write(|tx| {
        let existing: Option<(String, String, i64, bool, i64, i64, i64)> = tx
            .query_row(
                "SELECT description, ast_json, sort_order, is_pinned, name_revision, query_revision, created_at
                 FROM personal_focus_presets WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((description, ast_json, sort_order, is_pinned, name_rev, query_rev, created_at)) =
            existing
        else {
            return Err(DbError::NotFound(format!("focus preset {id}")));
        };
        if name_rev != expected_name_revision {
            return Err(DbError::StaleRevision {
                expected: expected_name_revision,
                actual: name_rev,
            });
        }
        let duplicate: Option<String> = tx
            .query_row(
                "SELECT id FROM personal_focus_presets WHERE normalized_name = ?1 AND id <> ?2 LIMIT 1",
                params![norm, id],
                |r| r.get(0),
            )
            .optional()?;
        if duplicate.is_some() {
            return Err(DbError::invalid_arg("Focus preset name already exists"));
        }
        let next_name_rev = name_rev + 1;
        tx.execute(
            "UPDATE personal_focus_presets
             SET name = ?2, normalized_name = ?3, name_revision = ?4, updated_at = ?5
             WHERE id = ?1",
            params![id, trimmed, norm, next_name_rev, now],
        )?;
        bump_browse_revision_tx(tx, "focus", now)?;
        Ok(FocusSavedPreset {
            id: id.to_string(),
            name: trimmed.to_string(),
            normalized_name: norm,
            description,
            ast_json,
            sort_order,
            is_pinned,
            name_revision: next_name_rev,
            query_revision: query_rev,
            created_at,
            updated_at: now,
        })
    })
}

pub fn delete_preset(
    db: &TwilightDb,
    id: &str,
    expected_query_revision: Option<i64>,
) -> DbResult<bool> {
    let now = now_epoch_ms();
    db.write(|tx| {
        if let Some(expected) = expected_query_revision {
            let actual: Option<i64> = tx
                .query_row(
                    "SELECT query_revision FROM personal_focus_presets WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let actual = actual.unwrap_or(0);
            if expected != actual {
                return Err(DbError::StaleRevision { expected, actual });
            }
        }
        let deleted = tx.execute("DELETE FROM personal_focus_presets WHERE id = ?1", params![id])?;
        if deleted > 0 {
            bump_browse_revision_tx(tx, "focus", now)?;
        }
        Ok(deleted > 0)
    })
}

pub fn record_focus_history(
    db: &TwilightDb,
    preset_id: Option<&str>,
    ast_json: &str,
) -> DbResult<()> {
    let trimmed = ast_json.trim();
    if trimmed.is_empty() {
        return Err(DbError::invalid_arg("Focus history ast_json cannot be empty"));
    }
    serde_json::from_str::<serde_json::Value>(trimmed)
        .map_err(|err| DbError::invalid_arg(format!("Invalid focus AST JSON: {err}")))?;
    let now = now_epoch_ms();
    let cleaned_preset = preset_id.map(str::trim).filter(|s| !s.is_empty());
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_focus_history(preset_id, ast_json, used_at) VALUES (?1, ?2, ?3)",
            params![cleaned_preset, trimmed, now],
        )?;
        Ok(())
    })
}

// =========================================================================
// Recursive Boolean AST -> Parameterized SQL Compiler
// =========================================================================

const EFFECTIVE_RATING_SQL: &str = "COALESCE(
    t.rating_steps,
    (SELECT prv.steps FROM personal_rating_values prv
     WHERE prv.target_key = json_array('entity', 'track', t.id) LIMIT 1),
    (SELECT prv.steps FROM personal_rating_values prv
     WHERE prv.target_key = json_array('entity', 'recording', t.recording_key) LIMIT 1),
    (SELECT prv.steps FROM personal_rating_values prv
     WHERE prv.target_key = json_array('entity', 'recording', t.id) LIMIT 1),
    (SELECT prv.steps FROM catalog_sources cs
     JOIN personal_rating_values prv ON prv.target_key = json_array('entity', 'recording', cs.recording_id)
     WHERE cs.provider = t.source AND cs.track_id = t.id LIMIT 1),
    (SELECT prv.steps FROM catalog_sources cs
     JOIN metadata_identity_links mil
       ON mil.entity_id = cs.recording_id AND mil.kind = 'recording'
      AND mil.state = 'confirmed' AND mil.target_id IS NOT NULL
     JOIN personal_rating_values prv ON prv.target_key = json_array('identity', 'recording', mil.target_id)
     WHERE cs.provider = t.source AND cs.track_id = t.id LIMIT 1)
)";

const IS_FAVORITE_SQL: &str = "(NOT EXISTS (
    SELECT 1 FROM personal_preference_values ppv_ov
    WHERE ppv_ov.target_key = json_array('entity', 'track', t.id)
      AND ppv_ov.state IN ('ban', 'none')
) AND (t.is_favorite = 1 OR EXISTS (
    SELECT 1 FROM personal_preference_values ppv
    WHERE ppv.state = 'favorite' AND (
        ppv.target_key = json_array('entity', 'track', t.id)
        OR ppv.target_key = json_array('entity', 'recording', t.recording_key)
        OR ppv.target_key = json_array('entity', 'recording', t.id)
        OR EXISTS (
            SELECT 1 FROM catalog_sources cs
            WHERE cs.provider = t.source AND cs.track_id = t.id
              AND (
                  ppv.target_key = json_array('entity', 'recording', cs.recording_id)
                  OR EXISTS (
                      SELECT 1 FROM metadata_identity_links mil
                      WHERE mil.entity_id = cs.recording_id AND mil.kind = 'recording'
                        AND mil.state = 'confirmed' AND mil.target_id IS NOT NULL
                        AND ppv.target_key = json_array('identity', 'recording', mil.target_id)
                  )
              )
        )
    )
)))";

const IS_BANNED_TRACK_OR_REC_SQL: &str = "(NOT EXISTS (
    SELECT 1 FROM personal_preference_values ppv_ov
    WHERE ppv_ov.target_key = json_array('entity', 'track', t.id)
      AND ppv_ov.state IN ('favorite', 'none')
) AND EXISTS (
    SELECT 1 FROM personal_preference_values ppv
    WHERE ppv.state = 'ban' AND (
        ppv.target_key = json_array('entity', 'track', t.id)
        OR ppv.target_key = json_array('entity', 'recording', t.recording_key)
        OR ppv.target_key = json_array('entity', 'recording', t.id)
        OR EXISTS (
            SELECT 1 FROM catalog_sources cs
            WHERE cs.provider = t.source AND cs.track_id = t.id
              AND (
                  ppv.target_key = json_array('entity', 'recording', cs.recording_id)
                  OR EXISTS (
                      SELECT 1 FROM metadata_identity_links mil
                      WHERE mil.entity_id = cs.recording_id AND mil.kind = 'recording'
                        AND mil.state = 'confirmed' AND mil.target_id IS NOT NULL
                        AND ppv.target_key = json_array('identity', 'recording', mil.target_id)
                  )
              )
        )
    )
))";

const IS_AUTO_PLAYBACK_BLOCKED_SQL: &str = "EXISTS (
    SELECT 1 FROM personal_preference_values ppv
    WHERE ppv.state = 'ban' AND (
        ppv.target_key = json_array('entity', 'track', t.id)
        OR ppv.target_key = json_array('entity', 'recording', t.recording_key)
        OR ppv.target_key = json_array('entity', 'recording', t.id)
        OR ppv.target_key = json_array('entity', 'release', t.album_key)
        OR EXISTS (
            SELECT 1 FROM track_artist_credits tac
            WHERE tac.track_id = t.id
              AND ppv.target_key = json_array('entity', 'artist', tac.artist_key)
        )
        OR EXISTS (
            SELECT 1 FROM catalog_sources cs
            WHERE cs.provider = t.source AND cs.track_id = t.id
              AND (
                  ppv.target_key = json_array('entity', 'recording', cs.recording_id)
                  OR (cs.release_id IS NOT NULL AND ppv.target_key = json_array('entity', 'release', cs.release_id))
                  OR EXISTS (
                      SELECT 1 FROM catalog_source_artists csa
                      WHERE csa.source_id = cs.id
                        AND ppv.target_key = json_array('entity', 'artist', csa.artist_id)
                  )
                  OR EXISTS (
                      SELECT 1 FROM metadata_identity_links mil
                      WHERE mil.state = 'confirmed' AND mil.target_id IS NOT NULL
                        AND (
                            (mil.kind = 'recording' AND mil.entity_id = cs.recording_id
                             AND ppv.target_key = json_array('identity', 'recording', mil.target_id))
                            OR (mil.kind = 'release' AND cs.release_id IS NOT NULL
                                AND mil.entity_id = cs.release_id
                                AND ppv.target_key = json_array('identity', 'release', mil.target_id))
                            OR (mil.kind = 'artist'
                                AND EXISTS (
                                    SELECT 1 FROM catalog_source_artists csa
                                    WHERE csa.source_id = cs.id AND csa.artist_id = mil.entity_id
                                )
                                AND ppv.target_key = json_array('identity', 'artist', mil.target_id))
                        )
                  )
              )
        )
    )
)";

fn compile_focus_node(
    conn: &Connection,
    node: &FocusNode,
    now_ms: i64,
    params: &mut Vec<Value>,
) -> DbResult<String> {
    match node {
        FocusNode::All { children } => {
            if children.is_empty() {
                return Ok("1=1".to_string());
            }
            let mut parts = Vec::with_capacity(children.len());
            for child in children {
                parts.push(compile_focus_node(conn, child, now_ms, params)?);
            }
            Ok(format!("({})", parts.join(" AND ")))
        }
        FocusNode::Any { children } => {
            if children.is_empty() {
                return Ok("1=0".to_string());
            }
            let mut parts = Vec::with_capacity(children.len());
            for child in children {
                parts.push(compile_focus_node(conn, child, now_ms, params)?);
            }
            Ok(format!("({})", parts.join(" OR ")))
        }
        FocusNode::Not { child } => {
            let inner = compile_focus_node(conn, child, now_ms, params)?;
            Ok(format!("(NOT ({inner}))"))
        }
        FocusNode::Genre { genre_id } => {
            let (genre_ids, tokens) = resolve_genre_match_scope_conn(conn, genre_id, true)?;
            if genre_ids.is_empty() && tokens.is_empty() {
                return Ok("1=0".to_string());
            }
            let matching_raw = matching_raw(conn, &genre_ids, &tokens)?;
            let genre_ids_json = serde_json::to_string(&genre_ids)?;
            let raw_genres_json = serde_json::to_string(&matching_raw)?;
            params.push(Value::from(genre_ids_json.clone()));
            params.push(Value::from(genre_ids_json));
            params.push(Value::from(raw_genres_json));
            Ok("(
                EXISTS (
                    SELECT 1 FROM music_genre_overrides mgo
                    JOIN json_each(mgo.genre_ids_json) je
                    WHERE mgo.target_kind = 'source' AND mgo.target_id = t.id
                      AND je.value IN (SELECT value FROM json_each(?))
                )
                OR (
                    NOT EXISTS (
                        SELECT 1 FROM music_genre_overrides mgo
                        WHERE mgo.target_kind = 'source' AND mgo.target_id = t.id
                    )
                    AND (
                        EXISTS (
                            SELECT 1 FROM music_genre_entity_links mgel
                            WHERE mgel.genre_id IN (SELECT value FROM json_each(?))
                              AND (
                                  mgel.target_key = json_array('entity', 'track', t.id)
                                  OR mgel.target_key = json_array('entity', 'recording', t.recording_key)
                                  OR mgel.target_key = json_array('entity', 'recording', t.id)
                                  OR mgel.target_key = t.id
                                  OR EXISTS (
                                      SELECT 1 FROM catalog_sources cs
                                      WHERE cs.provider = t.source AND cs.track_id = t.id
                                        AND mgel.target_key = json_array('entity', 'recording', cs.recording_id)
                                  )
                              )
                        )
                        OR (t.source,t.genre) IN (SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') FROM json_each(?))
                    )
                )
            )"
            .to_string())
        }
        FocusNode::Tag { tag_id } => {
            let trimmed = tag_id.trim();
            if trimmed.is_empty() {
                return Ok("1=0".to_string());
            }
            params.push(Value::from(trimmed.to_string()));
            Ok("EXISTS (
                SELECT 1 FROM personal_tag_assignments pta
                WHERE pta.tag_id = ?
                  AND (
                      pta.target_key = json_array('entity', 'track', t.id)
                      OR pta.target_key = json_array('entity', 'recording', t.recording_key)
                      OR pta.target_key = json_array('entity', 'recording', t.id)
                      OR EXISTS (
                          SELECT 1 FROM catalog_sources cs
                          WHERE cs.provider = t.source AND cs.track_id = t.id
                            AND (
                                pta.target_key = json_array('entity', 'recording', cs.recording_id)
                                OR EXISTS (
                                    SELECT 1 FROM metadata_identity_links mil
                                    WHERE mil.entity_id = cs.recording_id AND mil.kind = 'recording'
                                      AND mil.state = 'confirmed' AND mil.target_id IS NOT NULL
                                      AND pta.target_key = json_array('identity', 'recording', mil.target_id)
                                )
                            )
                      )
                  )
            )"
            .to_string())
        }
        FocusNode::Rating {
            min_steps,
            max_steps,
        } => {
            if min_steps.is_none() && max_steps.is_none() {
                return Ok("1=1".to_string());
            }
            let mut clauses = vec![format!("({EFFECTIVE_RATING_SQL}) IS NOT NULL")];
            if let Some(min) = min_steps {
                clauses.push(format!("({EFFECTIVE_RATING_SQL}) >= ?"));
                params.push(Value::from(*min));
            }
            if let Some(max) = max_steps {
                clauses.push(format!("({EFFECTIVE_RATING_SQL}) <= ?"));
                params.push(Value::from(*max));
            }
            Ok(format!("({})", clauses.join(" AND ")))
        }
        FocusNode::Preference { state } => match state.trim().to_ascii_lowercase().as_str() {
            "favorite" => Ok(IS_FAVORITE_SQL.to_string()),
            "ban" => Ok(IS_BANNED_TRACK_OR_REC_SQL.to_string()),
            "none" => Ok(format!(
                "(NOT ({IS_FAVORITE_SQL}) AND NOT ({IS_BANNED_TRACK_OR_REC_SQL}))"
            )),
            _ => Ok("1=0".to_string()),
        },
        FocusNode::AutomaticPlaybackBlocked { blocked } => {
            if *blocked {
                Ok(IS_AUTO_PLAYBACK_BLOCKED_SQL.to_string())
            } else {
                Ok(format!("(NOT ({IS_AUTO_PLAYBACK_BLOCKED_SQL}))"))
            }
        }
        FocusNode::Year { min, max } => {
            if min.is_none() && max.is_none() {
                return Ok("1=1".to_string());
            }
            let mut clauses = vec!["t.year IS NOT NULL".to_string()];
            if let Some(min_year) = min {
                clauses.push("t.year >= ?".to_string());
                params.push(Value::from(i64::from(*min_year)));
            }
            if let Some(max_year) = max {
                clauses.push("t.year <= ?".to_string());
                params.push(Value::from(i64::from(*max_year)));
            }
            Ok(format!("({})", clauses.join(" AND ")))
        }
        FocusNode::Source { filter } => {
            let mut clauses = Vec::new();
            if let Some(provider) = filter.provider.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                clauses.push("LOWER(t.source) = LOWER(?)".to_string());
                params.push(Value::from(provider.to_string()));
            }
            if let Some(kind) = filter.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                match kind.to_ascii_lowercase().as_str() {
                    "lossless" => clauses.push("(t.is_lossless = 1)".to_string()),
                    "hires" | "hi-res" | "hi_res" => clauses.push("(t.is_hi_res = 1)".to_string()),
                    "lossy" => clauses.push("(t.is_lossless = 0)".to_string()),
                    "dsd" => clauses.push(
                        "(instr(LOWER(t.codec), 'dsd') > 0 OR LOWER(t.codec) IN ('dsf', 'dff') OR LOWER(t.file_name) LIKE '%.dsf' OR LOWER(t.file_name) LIKE '%.dff')".to_string(),
                    ),
                    other => {
                        let ext_suffix = format!(".{other}");
                        clauses.push(
                            "(LOWER(t.codec) = ? OR (LENGTH(t.file_name) >= LENGTH(?) AND LOWER(SUBSTR(t.file_name, -LENGTH(?))) = ?))"
                                .to_string(),
                        );
                        params.push(Value::from(other.to_string()));
                        params.push(Value::from(ext_suffix.clone()));
                        params.push(Value::from(ext_suffix.clone()));
                        params.push(Value::from(ext_suffix));
                    }
                }
            }
            if let Some(source_id) = filter.source_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                clauses.push(
                    "(t.id = ? OR COALESCE(t.source_track_id, '') = ? OR EXISTS (
                        SELECT 1 FROM catalog_sources cs
                        WHERE cs.provider = t.source AND cs.track_id = t.id
                          AND (cs.id = ? OR cs.source_key = ?)
                    ))"
                    .to_string(),
                );
                for _ in 0..4 {
                    params.push(Value::from(source_id.to_string()));
                }
            }
            if let Some(avail) = filter
                .availability
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match avail.to_ascii_lowercase().as_str() {
                    "available" | "indexed" => {
                        clauses.push(
                            "(NOT EXISTS (SELECT 1 FROM physical_files pf WHERE pf.file_key = t.file_key AND pf.missing_since IS NOT NULL)
                              AND NOT EXISTS (SELECT 1 FROM catalog_sources cs WHERE cs.provider = t.source AND cs.track_id = t.id AND cs.availability = 'missing'))"
                                .to_string(),
                        );
                    }
                    "missing" | "unavailable" => {
                        clauses.push(
                            "(EXISTS (SELECT 1 FROM physical_files pf WHERE pf.file_key = t.file_key AND pf.missing_since IS NOT NULL)
                              OR EXISTS (SELECT 1 FROM catalog_sources cs WHERE cs.provider = t.source AND cs.track_id = t.id AND cs.availability = 'missing'))"
                                .to_string(),
                        );
                    }
                    other => {
                        clauses.push(
                            "EXISTS (SELECT 1 FROM catalog_sources cs WHERE cs.provider = t.source AND cs.track_id = t.id AND LOWER(cs.availability) = ?)"
                                .to_string(),
                        );
                        params.push(Value::from(other.to_string()));
                    }
                }
            }
            if clauses.is_empty() {
                Ok("1=1".to_string())
            } else {
                Ok(format!("({})", clauses.join(" AND ")))
            }
        }
        FocusNode::LastPlayed { days } => {
            let cutoff = now_ms.saturating_sub(i64::from(*days).saturating_mul(MS_PER_DAY));
            params.push(Value::from(cutoff));
            Ok("(t.last_played_at > 0 AND t.last_played_at >= ?)".to_string())
        }
        FocusNode::NotPlayedWithinDays { days } => {
            let cutoff = now_ms.saturating_sub(i64::from(*days).saturating_mul(MS_PER_DAY));
            params.push(Value::from(cutoff));
            Ok("(t.last_played_at = 0 OR t.last_played_at < ?)".to_string())
        }
        FocusNode::Classification { dimension, value } => {
            let dim = dimension.trim();
            let val = value.trim();
            if dim.is_empty() || val.is_empty() {
                return Ok("1=0".to_string());
            }
            params.push(Value::from(dim.to_lowercase()));
            params.push(Value::from(val.to_lowercase()));
            Ok("EXISTS (
                SELECT 1 FROM classification_dimension_values cdv
                WHERE LOWER(cdv.dimension) = ?
                  AND LOWER(cdv.value) = ?
                  AND (
                      cdv.target_key = json_array('entity', 'track', t.id)
                      OR cdv.target_key = json_array('entity', 'recording', t.recording_key)
                      OR cdv.target_key = json_array('entity', 'recording', t.id)
                      OR cdv.target_key = json_array('entity', 'release', t.album_key)
                      OR cdv.target_key = t.id
                      OR EXISTS (
                          SELECT 1 FROM catalog_sources cs
                          WHERE cs.provider = t.source AND cs.track_id = t.id
                            AND (
                                cdv.target_key = json_array('entity', 'recording', cs.recording_id)
                                OR (cs.release_id IS NOT NULL AND cdv.target_key = json_array('entity', 'release', cs.release_id))
                            )
                      )
                  )
            )"
            .to_string())
        }
        FocusNode::Text { query } => {
            let q = query.trim().to_lowercase();
            if q.is_empty() {
                return Ok("1=1".to_string());
            }
            for _ in 0..7 {
                params.push(Value::from(q.clone()));
            }
            Ok("(
                instr(LOWER(t.title), ?) > 0
                OR instr(LOWER(t.artist), ?) > 0
                OR instr(LOWER(t.album), ?) > 0
                OR instr(LOWER(t.genre), ?) > 0
                OR instr(LOWER(t.pinyin_title), ?) > 0
                OR instr(LOWER(t.pinyin_artist), ?) > 0
                OR instr(LOWER(t.search_norm_text), ?) > 0
            )"
            .to_string())
        }
    }
}

fn compile_where_clause(
    conn: &Connection,
    query: &FocusQuery,
    now_ms: i64,
) -> DbResult<(String, Vec<Value>)> {
    let mut params = Vec::new();
    let where_sql = match &query.root {
        Some(node) => compile_focus_node(conn, node, now_ms, &mut params)?,
        None => "1=1".to_string(),
    };
    Ok((where_sql, params))
}

fn format_track_subtitle(artist: &str, album: &str) -> String {
    match (artist.trim(), album.trim()) {
        ("", "") => String::new(),
        (a, "") => a.to_string(),
        ("", al) => al.to_string(),
        (a, al) => format!("{a} · {al}"),
    }
}

fn build_recording_order_clause(sort: FocusSortField, sort_desc: bool) -> &'static str {
    let dir = if sort_desc { "DESC" } else { "ASC" };
    match (sort, dir) {
        (FocusSortField::Relevance, "DESC") => "t.rowid_seq DESC, t.id ASC",
        (FocusSortField::Relevance, _) => "t.rowid_seq ASC, t.id ASC",
        (FocusSortField::Title, "DESC") => "t.sort_title_blob DESC, t.id ASC",
        (FocusSortField::Title, _) => "t.sort_title_blob ASC, t.id ASC",
        (FocusSortField::AddedAt, "DESC") => "t.added_at DESC, t.id ASC",
        (FocusSortField::AddedAt, _) => "t.added_at ASC, t.id ASC",
        (FocusSortField::LastPlayed, "DESC") => "t.last_played_at DESC, t.id ASC",
        (FocusSortField::LastPlayed, _) => "t.last_played_at ASC, t.id ASC",
        (FocusSortField::Rating, "DESC") => {
            "COALESCE(eff_rating, -1) DESC, t.sort_title_blob ASC, t.id ASC"
        }
        (FocusSortField::Rating, _) => {
            "COALESCE(eff_rating, 999) ASC, t.sort_title_blob ASC, t.id ASC"
        }
        (FocusSortField::Random, _) => "t.id ASC",
    }
}

fn build_release_order_clause(sort: FocusSortField, sort_desc: bool) -> &'static str {
    let dir = if sort_desc { "DESC" } else { "ASC" };
    match (sort, dir) {
        (FocusSortField::Relevance, "DESC") => "max_rowid DESC, rel_id ASC",
        (FocusSortField::Relevance, _) => "min_rowid ASC, rel_id ASC",
        (FocusSortField::Title, "DESC") => "rel_title COLLATE NOCASE DESC, rel_id ASC",
        (FocusSortField::Title, _) => "rel_title COLLATE NOCASE ASC, rel_id ASC",
        (FocusSortField::AddedAt, "DESC") => "max_added_at DESC, rel_id ASC",
        (FocusSortField::AddedAt, _) => "max_added_at ASC, rel_id ASC",
        (FocusSortField::LastPlayed, "DESC") => "max_last_played DESC, rel_id ASC",
        (FocusSortField::LastPlayed, _) => "max_last_played ASC, rel_id ASC",
        (FocusSortField::Rating, "DESC") => {
            "COALESCE(rel_rating, -1) DESC, rel_title COLLATE NOCASE ASC, rel_id ASC"
        }
        (FocusSortField::Rating, _) => {
            "COALESCE(rel_rating, 999) ASC, rel_title COLLATE NOCASE ASC, rel_id ASC"
        }
        (FocusSortField::Random, _) => "rel_id ASC",
    }
}

pub fn evaluate_focus_query(db: &TwilightDb, query: &FocusQuery) -> DbResult<FocusPage> {
    let now_ms = now_epoch_ms();
    let limit = if query.limit == 0 {
        DEFAULT_FOCUS_LIMIT
    } else {
        query.limit
    };
    let offset = query.offset;

    db.read(|conn| {
        let token = focus_token_conn(conn)?;
        let (where_sql, base_params) = compile_where_clause(conn, query, now_ms)?;

        match query.entity_kind {
            FocusEntityKind::Recording => {
                if query.sort == FocusSortField::Random {
                    let sql = format!(
                        "SELECT t.id, t.title, t.artist, t.album,
                                ({EFFECTIVE_RATING_SQL}) AS eff_rating,
                                CASE WHEN ({IS_FAVORITE_SQL}) THEN 1 ELSE 0 END AS eff_fav
                         FROM tracks t
                         WHERE {where_sql}"
                    );
                    let mut stmt = conn.prepare(&sql)?;
                    let mut all_items: Vec<FocusPageItem> = stmt
                        .query_map(params_from_iter(base_params.iter()), |r| {
                            let artist: String = r.get(2)?;
                            let album: String = r.get(3)?;
                            Ok(FocusPageItem {
                                id: r.get(0)?,
                                title: r.get(1)?,
                                subtitle: format_track_subtitle(&artist, &album),
                                rating_steps: r.get(4)?,
                                is_favorite: r.get::<_, i64>(5)? != 0,
                            })
                        })?
                        .collect::<Result<Vec<_>, _>>()?;

                    let seed = query.random_seed.as_deref().unwrap_or("default");
                    all_items.sort_by(|a, b| {
                        let ra = focus_random_rank(seed, &a.id);
                        let rb = focus_random_rank(seed, &b.id);
                        let ord = if query.sort_desc {
                            rb.cmp(&ra)
                        } else {
                            ra.cmp(&rb)
                        };
                        ord.then_with(|| a.id.cmp(&b.id))
                    });

                    let total = all_items.len();
                    let start = offset.min(total);
                    let end = start.saturating_add(limit).min(total);
                    return Ok(FocusPage {
                        total,
                        offset,
                        items: all_items[start..end].to_vec(),
                        token,
                    });
                }

                let count_sql = format!("SELECT COUNT(*) FROM tracks t WHERE {where_sql}");
                let total: usize =
                    conn.query_row(&count_sql, params_from_iter(base_params.iter()), |r| {
                        r.get(0)
                    })?;

                let order_sql = build_recording_order_clause(query.sort, query.sort_desc);
                let data_sql = format!(
                    "SELECT t.id, t.title, t.artist, t.album,
                            ({EFFECTIVE_RATING_SQL}) AS eff_rating,
                            CASE WHEN ({IS_FAVORITE_SQL}) THEN 1 ELSE 0 END AS eff_fav
                     FROM tracks t
                     WHERE {where_sql}
                     ORDER BY {order_sql}
                     LIMIT ? OFFSET ?"
                );
                let mut page_params = base_params;
                page_params.push(Value::from(limit as i64));
                page_params.push(Value::from(offset as i64));

                let mut stmt = conn.prepare(&data_sql)?;
                let items = stmt
                    .query_map(params_from_iter(page_params.iter()), |r| {
                        let artist: String = r.get(2)?;
                        let album: String = r.get(3)?;
                        Ok(FocusPageItem {
                            id: r.get(0)?,
                            title: r.get(1)?,
                            subtitle: format_track_subtitle(&artist, &album),
                            rating_steps: r.get(4)?,
                            is_favorite: r.get::<_, i64>(5)? != 0,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                Ok(FocusPage {
                    total,
                    offset,
                    items,
                    token,
                })
            }
            FocusEntityKind::Release => {
                let grouped_cte = format!(
                    "WITH matched AS (
                        SELECT
                            CASE WHEN t.album_key <> '' THEN t.album_key ELSE t.id END AS rel_id,
                            COALESCE(NULLIF(a.title, ''), NULLIF(t.album, ''), t.title) AS rel_title,
                            COALESCE(NULLIF(a.album_artist, ''), NULLIF(t.album_artist, ''), t.artist) AS rel_subtitle,
                            t.rowid_seq,
                            t.added_at,
                            t.last_played_at,
                            ({EFFECTIVE_RATING_SQL}) AS eff_rating,
                            CASE WHEN ({IS_FAVORITE_SQL}) THEN 1 ELSE 0 END AS eff_fav
                        FROM tracks t
                        LEFT JOIN albums a ON a.album_key = t.album_key
                        WHERE {where_sql}
                    ),
                    grouped AS (
                        SELECT
                            rel_id,
                            MIN(rel_title) AS rel_title,
                            MIN(rel_subtitle) AS rel_subtitle,
                            MIN(rowid_seq) AS min_rowid,
                            MAX(rowid_seq) AS max_rowid,
                            MAX(added_at) AS max_added_at,
                            MAX(last_played_at) AS max_last_played,
                            COALESCE(
                                (SELECT prv.steps FROM personal_rating_values prv
                                 WHERE prv.target_key = json_array('entity', 'release', rel_id) LIMIT 1),
                                MAX(eff_rating)
                            ) AS rel_rating,
                            CASE WHEN EXISTS (
                                SELECT 1 FROM personal_preference_values ppv
                                WHERE ppv.state = 'favorite'
                                  AND ppv.target_key = json_array('entity', 'release', rel_id)
                            ) OR MAX(eff_fav) = 1 THEN 1 ELSE 0 END AS rel_fav
                        FROM matched
                        GROUP BY rel_id
                    )"
                );

                if query.sort == FocusSortField::Random {
                    let sql = format!(
                        "{grouped_cte} SELECT rel_id, rel_title, rel_subtitle, rel_rating, rel_fav FROM grouped"
                    );
                    let mut stmt = conn.prepare(&sql)?;
                    let mut all_items: Vec<FocusPageItem> = stmt
                        .query_map(params_from_iter(base_params.iter()), |r| {
                            Ok(FocusPageItem {
                                id: r.get(0)?,
                                title: r.get(1)?,
                                subtitle: r.get(2)?,
                                rating_steps: r.get(3)?,
                                is_favorite: r.get::<_, i64>(4)? != 0,
                            })
                        })?
                        .collect::<Result<Vec<_>, _>>()?;

                    let seed = query.random_seed.as_deref().unwrap_or("default");
                    all_items.sort_by(|a, b| {
                        let ra = focus_random_rank(seed, &a.id);
                        let rb = focus_random_rank(seed, &b.id);
                        let ord = if query.sort_desc {
                            rb.cmp(&ra)
                        } else {
                            ra.cmp(&rb)
                        };
                        ord.then_with(|| a.id.cmp(&b.id))
                    });
                    let total = all_items.len();
                    let start = offset.min(total);
                    let end = start.saturating_add(limit).min(total);
                    return Ok(FocusPage {
                        total,
                        offset,
                        items: all_items[start..end].to_vec(),
                        token,
                    });
                }

                let count_sql = format!("{grouped_cte} SELECT COUNT(*) FROM grouped");
                let total: usize =
                    conn.query_row(&count_sql, params_from_iter(base_params.iter()), |r| {
                        r.get(0)
                    })?;

                let order_sql = build_release_order_clause(query.sort, query.sort_desc);
                let data_sql = format!(
                    "{grouped_cte}
                     SELECT rel_id, rel_title, rel_subtitle, rel_rating, rel_fav
                     FROM grouped
                     ORDER BY {order_sql}
                     LIMIT ? OFFSET ?"
                );
                let mut page_params = base_params;
                page_params.push(Value::from(limit as i64));
                page_params.push(Value::from(offset as i64));

                let mut stmt = conn.prepare(&data_sql)?;
                let items = stmt
                    .query_map(params_from_iter(page_params.iter()), |r| {
                        Ok(FocusPageItem {
                            id: r.get(0)?,
                            title: r.get(1)?,
                            subtitle: r.get(2)?,
                            rating_steps: r.get(3)?,
                            is_favorite: r.get::<_, i64>(4)? != 0,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                Ok(FocusPage {
                    total,
                    offset,
                    items,
                    token,
                })
            }
        }
    })
}

pub fn evaluate_focus_track_ids(db: &TwilightDb, query: &FocusQuery) -> DbResult<Vec<String>> {
    let now_ms = now_epoch_ms();
    db.read(|conn| {
        let (where_sql, params) = compile_where_clause(conn, query, now_ms)?;
        if query.sort == FocusSortField::Random {
            let sql = format!("SELECT t.id FROM tracks t WHERE {where_sql}");
            let mut stmt = conn.prepare(&sql)?;
            let mut ids: Vec<String> = stmt
                .query_map(params_from_iter(params.iter()), |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let seed = query.random_seed.as_deref().unwrap_or("default");
            ids.sort_by(|a, b| {
                let ra = focus_random_rank(seed, a);
                let rb = focus_random_rank(seed, b);
                let ord = if query.sort_desc {
                    rb.cmp(&ra)
                } else {
                    ra.cmp(&rb)
                };
                ord.then_with(|| a.cmp(b))
            });
            return Ok(ids);
        }

        let order_sql = build_recording_order_clause(query.sort, query.sort_desc);
        let sql = format!(
            "SELECT t.id, ({EFFECTIVE_RATING_SQL}) AS eff_rating
             FROM tracks t
             WHERE {where_sql}
             ORDER BY {order_sql}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let ids = stmt
            .query_map(params_from_iter(params.iter()), |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    })
}

pub fn compute_focus_facets(db: &TwilightDb, query: &FocusQuery) -> DbResult<FocusFacetsPage> {
    let now_ms = now_epoch_ms();
    db.read(|conn| {
        let (where_sql, params) = compile_where_clause(conn, query, now_ms)?;

        // 1. Fetch matched tracks for genre, provider, and year buckets.
        let sql = format!(
            "SELECT t.id, t.source, t.genre, t.year, t.recording_key
             FROM tracks t
             WHERE {where_sql}"
        );
        let tracks: Vec<(String, String, String, Option<i64>, String)> = {
            let mut stmt = conn.prepare(&sql)?;
            stmt.query_map(params_from_iter(params.iter()), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };

        if tracks.is_empty() {
            return Ok(FocusFacetsPage::default());
        }

        // Load genre metadata for canonical bucket labeling.
        let genre_names: HashMap<String, String> = {
            let mut stmt = conn.prepare("SELECT id, name FROM music_genres")?;
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<HashMap<_, _>, _>>()?
        };
        let token_to_genre = GenreAliases::load(conn)?;
        let source_overrides: HashMap<String, Vec<String>> = {
            let mut stmt = conn.prepare(
                "SELECT target_id, genre_ids_json FROM music_genre_overrides WHERE target_kind = 'source'",
            )?;
            let mut map = HashMap::new();
            for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (tid, raw) = row?;
                let ids: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                map.insert(tid, ids);
            }
            map
        };
        let entity_links: HashMap<String, Vec<String>> = {
            let mut stmt =
                conn.prepare("SELECT target_key, genre_id FROM music_genre_entity_links")?;
            let mut map: HashMap<String, Vec<String>> = HashMap::new();
            for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (tk, gid) = row?;
                map.entry(tk).or_default().push(gid);
            }
            map
        };
        let catalog_rec_by_track: HashMap<(String, String), String> = {
            let mut stmt =
                conn.prepare("SELECT provider, track_id, recording_id FROM catalog_sources")?;
            let mut map = HashMap::new();
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (prov, tid, rid) = row?;
                map.insert((prov, tid), rid);
            }
            map
        };

        let mut genre_counts: HashMap<String, (String, usize)> = HashMap::new();
        let mut provider_counts: HashMap<String, usize> = HashMap::new();
        let mut year_counts: HashMap<i64, usize> = HashMap::new();

        for (tid, source, genre_raw, year, rec_key) in &tracks {
            let prov = if source.trim().is_empty() {
                "local".to_string()
            } else {
                source.trim().to_string()
            };
            *provider_counts.entry(prov.clone()).or_insert(0) += 1;

            if let Some(y) = year {
                *year_counts.entry(*y).or_insert(0) += 1;
            }

            let mut track_genres: Vec<(String, String)> = Vec::new();
            let mut seen_for_track: HashSet<String> = HashSet::new();

            if let Some(override_ids) = source_overrides.get(tid) {
                for gid in override_ids {
                    if seen_for_track.insert(gid.clone()) {
                        let label = genre_names
                            .get(gid)
                            .cloned()
                            .unwrap_or_else(|| gid.clone());
                        track_genres.push((gid.clone(), label));
                    }
                }
            } else {
                // Check entity links
                let mut candidate_keys = vec![
                    build_target_key("entity", "track", tid),
                    build_target_key("entity", "recording", rec_key),
                    build_target_key("entity", "recording", tid),
                    tid.clone(),
                ];
                if let Some(cat_rec) = catalog_rec_by_track.get(&(prov.clone(), tid.clone())) {
                    candidate_keys.push(build_target_key("entity", "recording", cat_rec));
                }
                for key in candidate_keys {
                    if let Some(linked) = entity_links.get(&key) {
                        for gid in linked {
                            if seen_for_track.insert(gid.clone()) {
                                let label = genre_names
                                    .get(gid)
                                    .cloned()
                                    .unwrap_or_else(|| gid.clone());
                                track_genres.push((gid.clone(), label));
                            }
                        }
                    }
                }
                // Check raw tracks.genre tokens
                for tok in split_genre_values(genre_raw) {
                    let norm = normalize_genre_token(&tok);
                    if norm.is_empty() {
                        continue;
                    }
                    if let Some(gid) = token_to_genre.mapped(&prov,&norm) {
                        if seen_for_track.insert(gid.clone()) {
                            let label = genre_names
                                .get(gid)
                                .cloned()
                                .unwrap_or_else(|| gid.clone());
                            track_genres.push((gid.clone(), label));
                        }
                    } else if !token_to_genre.ignored(&prov,&norm) && seen_for_track.insert(norm.clone()) {
                        track_genres.push((norm, tok));
                    }
                }
            }

            for (key, label) in track_genres {
                genre_counts
                    .entry(key)
                    .and_modify(|(_, count)| *count += 1)
                    .or_insert((label, 1));
            }
        }

        let mut genres: Vec<FocusFacetBucket> = genre_counts
            .into_iter()
            .map(|(key, (label, count))| FocusFacetBucket { key, label, count })
            .collect();
        genres.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.key.cmp(&b.key))
        });
        genres.truncate(MAX_FACET_BUCKETS);

        let mut providers: Vec<FocusFacetBucket> = provider_counts
            .into_iter()
            .map(|(key, count)| FocusFacetBucket {
                label: key.clone(),
                key,
                count,
            })
            .collect();
        providers.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
        providers.truncate(MAX_FACET_BUCKETS);

        let mut years: Vec<FocusFacetBucket> = year_counts
            .into_iter()
            .map(|(year, count)| {
                let s = year.to_string();
                FocusFacetBucket {
                    key: s.clone(),
                    label: s,
                    count,
                }
            })
            .collect();
        years.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.key.cmp(&a.key)));
        years.truncate(MAX_FACET_BUCKETS);

        // 2. Tag facets directly over matched tracks via SQL.
        let tag_sql = format!(
            "WITH matched AS (
                SELECT t.id, t.source, t.recording_key FROM tracks t WHERE {where_sql}
             )
             SELECT pt.id, pt.display_name, COUNT(DISTINCT m.id) AS cnt
             FROM matched m
             JOIN personal_tag_assignments pta ON (
                 pta.target_key = json_array('entity', 'track', m.id)
                 OR pta.target_key = json_array('entity', 'recording', m.recording_key)
                 OR pta.target_key = json_array('entity', 'recording', m.id)
                 OR EXISTS (
                     SELECT 1 FROM catalog_sources cs
                     WHERE cs.provider = m.source AND cs.track_id = m.id
                       AND (
                           pta.target_key = json_array('entity', 'recording', cs.recording_id)
                           OR EXISTS (
                               SELECT 1 FROM metadata_identity_links mil
                               WHERE mil.entity_id = cs.recording_id AND mil.kind = 'recording'
                                 AND mil.state = 'confirmed' AND mil.target_id IS NOT NULL
                                 AND pta.target_key = json_array('identity', 'recording', mil.target_id)
                           )
                       )
                 )
             )
             JOIN personal_tags pt ON pt.id = pta.tag_id
             GROUP BY pt.id, pt.display_name
             ORDER BY cnt DESC, pt.display_name COLLATE NOCASE ASC, pt.id ASC
             LIMIT {MAX_FACET_BUCKETS}"
        );
        let mut tag_stmt = conn.prepare(&tag_sql)?;
        let tags = tag_stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok(FocusFacetBucket {
                    key: r.get(0)?,
                    label: r.get(1)?,
                    count: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(FocusFacetsPage {
            genres,
            tags,
            providers,
            years,
        })
    })
}
