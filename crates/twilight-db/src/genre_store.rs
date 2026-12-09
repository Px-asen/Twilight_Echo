//! Genre hierarchy, provider-scoped alias mappings, evidence, and manual overrides (`music_genres*`).

#[path = "genre_workspace.rs"]
mod workspace;
pub use workspace::{workspace_edit, workspace_map, workspace_read};

use std::collections::{BTreeMap, HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::{DbError, DbResult};
use crate::identity::split_genre_values;
use crate::library::{bump_browse_revision_tx, now_epoch_ms};
use crate::personal::build_target_key;
use crate::pool::TwilightDb;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreTarget {
    pub target_kind: String,
    pub target_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreNode {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub name_en: String,
    pub is_builtin: bool,
    pub description: String,
    pub parent_ids: Vec<String>,
    pub child_ids: Vec<String>,
    pub user_modified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreUnmappedItem {
    pub provider: String,
    pub normalized: String,
    pub raw_value: String,
    pub ignored: bool,
    pub occurrence_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreEvidenceItem {
    pub target_kind: String,
    pub target_id: String,
    pub evidence_key: String,
    pub provider: String,
    pub origin: String,
    pub provenance: String,
    pub values_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreSelection {
    pub target: GenreTarget,
    pub genre_ids: Vec<String>,
    pub overridden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenrePage {
    pub nodes: Vec<GenreNode>,
    pub unmapped: Vec<GenreUnmappedItem>,
}

/// Normalizes a genre token for case-insensitive matching (NFKC -> collapse whitespace -> lowercase).
pub(crate) fn evidence_values(raw:&str)->DbResult<Vec<String>> {
    let rows:Vec<serde_json::Value>=serde_json::from_str(raw)?;
    rows.into_iter().map(|v|v.as_str().or_else(||v.get("value").and_then(serde_json::Value::as_str)).map(str::to_owned)
        .ok_or_else(||DbError::invalid_arg("流派证据的原词缺失"))).collect()
}

pub(crate) fn normalize_genre_token(raw: &str) -> String {
    raw.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn slugify_base(name: &str, name_en: &str) -> String {
    let source = if !name_en.trim().is_empty() {
        name_en.trim()
    } else {
        name.trim()
    };
    let mut out = String::new();
    let mut last_dash = false;
    for ch in source.nfkc() {
        for lc in ch.to_lowercase() {
            if lc.is_alphanumeric() {
                out.push(lc);
                last_dash = false;
            } else if !out.is_empty() && !last_dash {
                out.push('-');
                last_dash = true;
            }
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        let hex = crate::identity::compute_stable_hex_id("", source);
        format!("custom-{}", &hex[..hex.len().min(12)])
    } else {
        trimmed
    }
}

fn allocate_unique_slug_and_id(
    conn: &Connection,
    name: &str,
    name_en: &str,
) -> DbResult<(String, String)> {
    let base = slugify_base(name, name_en);
    let mut suffix: usize = 0;
    loop {
        let slug = if suffix == 0 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        let id = format!("genre:{slug}");
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM music_genres WHERE id = ?1 OR slug = ?2)",
            params![id, slug],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok((slug, id));
        }
        suffix += 1;
    }
}

fn genre_exists(conn: &Connection, id: &str) -> DbResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM music_genres WHERE id = ?1)",
        params![id],
        |r| r.get(0),
    )
    .map_err(DbError::from)
}

/// BFS reachability check along `music_genre_edges(parent_genre_id -> child_genre_id)`.
pub(crate) fn is_genre_reachable_conn(
    conn: &Connection,
    start: &str,
    target: &str,
) -> DbResult<bool> {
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

/// Returns `genre_id` plus all transitive descendant genre IDs in deterministic BFS order.
pub(crate) fn resolve_genre_descendants_conn(
    conn: &Connection,
    genre_id: &str,
) -> DbResult<Vec<String>> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(genre_id.to_string());
    let mut stmt = conn.prepare_cached(
        "SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id = ?1 ORDER BY child_genre_id ASC",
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
}

fn load_genre_node_conn(conn: &Connection, id: &str) -> DbResult<GenreNode> {
    let mut node: GenreNode = conn
        .query_row(
            "SELECT id, slug, name, name_en, is_builtin, description, user_modified
             FROM music_genres WHERE id = ?1",
            params![id],
            |r| {
                Ok(GenreNode {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    name: r.get(2)?,
                    name_en: r.get(3)?,
                    is_builtin: r.get::<_, i64>(4)? != 0,
                    description: r.get(5)?,
                    parent_ids: Vec::new(),
                    child_ids: Vec::new(),
                    user_modified: r.get::<_, i64>(6)? != 0,
                })
            },
        )
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("genre {id}")))?;

    {
        let mut stmt = conn.prepare_cached(
            "SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id = ?1 ORDER BY parent_genre_id ASC",
        )?;
        node.parent_ids = stmt
            .query_map(params![id], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
    }
    {
        let mut stmt = conn.prepare_cached(
            "SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id = ?1 ORDER BY child_genre_id ASC",
        )?;
        node.child_ids = stmt
            .query_map(params![id], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
    }
    Ok(node)
}

fn dedup_preserve_order(items: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn validate_target_kind(target_kind: &str) -> DbResult<&str> {
    let kind = target_kind.trim();
    if kind != "source" && kind != "collection" {
        return Err(DbError::invalid_arg(format!(
            "invalid genre target_kind '{kind}'; expected 'source' or 'collection'"
        )));
    }
    Ok(kind)
}

use crate::genre_alias_index::{GenreAliases, matching_raw};

/// Resolves a genre identifier or name to `(resolved_genre_ids, normalized_matching_tokens)`.
/// Used by both `resolve_track_ids_for_genre` and `focus_store` `FocusNode::Genre`.
pub(crate) fn resolve_genre_match_scope_conn(
    conn: &Connection,
    genre_id_or_name: &str,
    include_descendants: bool,
) -> DbResult<(Vec<String>, HashSet<String>)> {
    let trimmed = genre_id_or_name.trim();
    if trimmed.is_empty() {
        return Ok((Vec::new(), HashSet::new()));
    }
    let norm_input = normalize_genre_token(trimmed);

    // 1. Resolve canonical genre ID if possible.
    let canonical_id: Option<String> = if genre_exists(conn, trimmed)? {
        Some(trimmed.to_string())
    } else {
        GenreAliases::load(conn)?.named(&norm_input).cloned()
    };

    let Some(root_id) = canonical_id else {
        let mut tokens = HashSet::new();
        if !norm_input.is_empty() {
            tokens.insert(norm_input);
        }
        return Ok((Vec::new(), tokens));
    };

    let genre_ids = if include_descendants {
        resolve_genre_descendants_conn(conn, &root_id)?
    } else {
        vec![root_id]
    };
    Ok((genre_ids, HashSet::new()))
}

pub fn list_tree(db: &TwilightDb) -> DbResult<Vec<GenreNode>> {
    db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, slug, name, name_en, is_builtin, description, user_modified
             FROM music_genres ORDER BY is_builtin DESC, name COLLATE NOCASE ASC, id ASC",
        )?;
        let mut nodes: Vec<GenreNode> = stmt
            .query_map([], |r| {
                Ok(GenreNode {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    name: r.get(2)?,
                    name_en: r.get(3)?,
                    is_builtin: r.get::<_, i64>(4)? != 0,
                    description: r.get(5)?,
                    parent_ids: Vec::new(),
                    child_ids: Vec::new(),
                    user_modified: r.get::<_, i64>(6)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut edges_stmt = conn.prepare(
            "SELECT parent_genre_id, child_genre_id FROM music_genre_edges
             ORDER BY parent_genre_id ASC, child_genre_id ASC",
        )?;
        let edges: Vec<(String, String)> = edges_stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;

        for (parent, child) in edges {
            if let Some(p) = nodes.iter_mut().find(|n| n.id == parent) {
                p.child_ids.push(child.clone());
            }
            if let Some(c) = nodes.iter_mut().find(|n| n.id == child) {
                c.parent_ids.push(parent);
            }
        }
        Ok(nodes)
    })
}

pub fn list_unmapped(db: &TwilightDb) -> DbResult<Vec<GenreUnmappedItem>> {
    db.read(|conn| {
        let mut items: BTreeMap<(String, String), (GenreUnmappedItem, bool)> = BTreeMap::new();

        // 1. Existing unmapped scoped aliases (WHERE genre_id IS NULL).
        {
            let mut stmt = conn.prepare(
                "SELECT provider, normalized, raw_value, ignored
                 FROM music_genre_scoped_aliases
                 WHERE genre_id IS NULL
                 ORDER BY ignored ASC, provider ASC, raw_value COLLATE NOCASE ASC",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? != 0,
                ))
            })? {
                let (provider, normalized, raw_value, ignored) = row?;
                let norm = normalize_genre_token(&normalized);
                items.insert(
                    (provider.clone(), norm.clone()),
                    (
                        GenreUnmappedItem {
                            provider,
                            normalized: norm,
                            raw_value,
                            ignored,
                            occurrence_count: 0,
                        },
                        true,
                    ),
                );
            }
        }

        let aliases = GenreAliases::load(conn)?;

        // 3. Scan distinct raw tokens from tracks.genre and count occurrences.
        {
            let mut stmt = conn.prepare("SELECT source, genre FROM tracks WHERE genre <> ''")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (source, genre_raw) = row?;
                let provider = if source.trim().is_empty() {
                    "local".to_string()
                } else {
                    source.trim().to_string()
                };
                for token in split_genre_values(&genre_raw) {
                    let norm = normalize_genre_token(&token);
                    if norm.is_empty() {
                        continue;
                    }
                    let key = (provider.clone(), norm.clone());
                    if aliases.mapped(&provider,&norm).is_some() {
                        continue;
                    }
                    items
                        .entry(key)
                        .and_modify(|(item, _)| {
                            item.occurrence_count += 1;
                        })
                        .or_insert_with(|| {
                            (
                                GenreUnmappedItem {
                                    provider: provider.clone(),
                                    normalized: norm,
                                    raw_value: token,
                                    ignored: false,
                                    occurrence_count: 1,
                                },
                                false,
                            )
                        });
                }
            }
        }

        let mut out: Vec<GenreUnmappedItem> = items
            .into_values()
            .map(|(mut item, from_table)| {
                if from_table && item.occurrence_count == 0 {
                    item.occurrence_count = 1;
                }
                item
            })
            .collect();

        out.sort_by(|a, b| {
            a.ignored
                .cmp(&b.ignored)
                .then_with(|| b.occurrence_count.cmp(&a.occurrence_count))
                .then_with(|| a.provider.cmp(&b.provider))
                .then_with(|| a.raw_value.to_lowercase().cmp(&b.raw_value.to_lowercase()))
                .then_with(|| a.normalized.cmp(&b.normalized))
        });

        Ok(out)
    })
}

pub fn create_genre(
    db: &TwilightDb,
    name: &str,
    name_en: &str,
    description: &str,
    parent_ids: &[String],
) -> DbResult<GenreNode> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(DbError::invalid_arg("Genre name cannot be empty"));
    }
    let trimmed_en = name_en.trim();
    let trimmed_desc = description.trim();
    let parents = dedup_preserve_order(parent_ids);
    let now = now_epoch_ms();

    db.write(|tx| {
        for p in &parents {
            if !genre_exists(tx, p)? {
                return Err(DbError::NotFound(format!("parent genre {p}")));
            }
        }
        let (slug, id) = allocate_unique_slug_and_id(tx, trimmed_name, trimmed_en)?;
        for p in &parents {
            if p == &id {
                return Err(DbError::invalid_arg("Genre cannot be its own parent"));
            }
        }
        tx.execute(
            "INSERT INTO music_genres(
                id, slug, name, name_en, is_builtin, description, dictionary_version, user_modified, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 0, ?5, 0, 1, ?6, ?6)",
            params![id, slug, trimmed_name, trimmed_en, trimmed_desc, now],
        )?;
        for p in &parents {
            if is_genre_reachable_conn(tx, &id, p)? {
                return Err(DbError::invalid_arg(format!(
                    "Adding parent {p} to {id} would create a cycle"
                )));
            }
            tx.execute(
                "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                params![p, id],
            )?;
        }
        bump_browse_revision_tx(tx, "genres", now)?;
        load_genre_node_conn(tx, &id)
    })
}

pub fn update_genre(
    db: &TwilightDb,
    id: &str,
    name: &str,
    name_en: &str,
    description: &str,
    parent_ids: Option<&[String]>,
) -> DbResult<GenreNode> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(DbError::invalid_arg("Genre name cannot be empty"));
    }
    let trimmed_en = name_en.trim();
    let trimmed_desc = description.trim();
    let now = now_epoch_ms();

    db.write(|tx| {
        if !genre_exists(tx, id)? {
            return Err(DbError::NotFound(format!("genre {id}")));
        }

        if let Some(raw_parents) = parent_ids {
            let parents = dedup_preserve_order(raw_parents);
            // Strictly validate ALL parents BEFORE mutating any edges.
            for p in &parents {
                if p == id {
                    return Err(DbError::invalid_arg(format!(
                        "Genre {id} cannot be its own parent"
                    )));
                }
                if !genre_exists(tx, p)? {
                    return Err(DbError::NotFound(format!("parent genre {p}")));
                }
                if is_genre_reachable_conn(tx, id, p)? {
                    return Err(DbError::invalid_arg(format!(
                        "Setting parent {p} for genre {id} would create a cycle"
                    )));
                }
            }
            tx.execute(
                "DELETE FROM music_genre_edges WHERE child_genre_id = ?1",
                params![id],
            )?;
            for p in &parents {
                tx.execute(
                    "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                    params![p, id],
                )?;
            }
        }

        tx.execute(
            "UPDATE music_genres
             SET name = ?2, name_en = ?3, description = ?4, user_modified = 1, updated_at = ?5
             WHERE id = ?1",
            params![id, trimmed_name, trimmed_en, trimmed_desc, now],
        )?;
        bump_browse_revision_tx(tx, "genres", now)?;
        load_genre_node_conn(tx, id)
    })
}

pub fn set_genre_parent(
    db: &TwilightDb,
    child_id: &str,
    parent_id: Option<&str>,
) -> DbResult<GenreNode> {
    let now = now_epoch_ms();
    let normalized_parent = parent_id.map(str::trim).filter(|s| !s.is_empty());

    db.write(|tx| {
        if !genre_exists(tx, child_id)? {
            return Err(DbError::NotFound(format!("genre {child_id}")));
        }
        if let Some(pid) = normalized_parent {
            if pid == child_id {
                return Err(DbError::invalid_arg(format!(
                    "Genre {child_id} cannot be its own parent"
                )));
            }
            if !genre_exists(tx, pid)? {
                return Err(DbError::NotFound(format!("parent genre {pid}")));
            }
            if is_genre_reachable_conn(tx, child_id, pid)? {
                return Err(DbError::invalid_arg(format!(
                    "Setting parent {pid} for genre {child_id} would create a cycle"
                )));
            }
        }

        tx.execute(
            "DELETE FROM music_genre_edges WHERE child_genre_id = ?1",
            params![child_id],
        )?;
        if let Some(pid) = normalized_parent {
            tx.execute(
                "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                params![pid, child_id],
            )?;
        }
        tx.execute(
            "UPDATE music_genres SET user_modified = 1, updated_at = ?2 WHERE id = ?1",
            params![child_id, now],
        )?;
        bump_browse_revision_tx(tx, "genres", now)?;
        load_genre_node_conn(tx, child_id)
    })
}

fn rewrite_overrides_for_removed_genre(
    tx: &rusqlite::Transaction<'_>,
    removed_id: &str,
    replacement_id: Option<&str>,
    now: i64,
) -> DbResult<()> {
    let rows: Vec<(String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT target_kind, target_id, genre_ids_json FROM music_genre_overrides",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?
    };

    for (target_kind, target_id, raw_json) in rows {
        let ids: Vec<String> = serde_json::from_str(&raw_json).unwrap_or_default();
        if !ids.iter().any(|g| g == removed_id) {
            continue;
        }
        let mut updated = Vec::with_capacity(ids.len());
        let mut seen = HashSet::new();
        for g in ids {
            let next = if g == removed_id {
                match replacement_id {
                    Some(rep) => rep.to_string(),
                    None => continue,
                }
            } else {
                g
            };
            if seen.insert(next.clone()) {
                updated.push(next);
            }
        }
        if updated.is_empty() {
            tx.execute(
                "DELETE FROM music_genre_overrides WHERE target_kind = ?1 AND target_id = ?2",
                params![target_kind, target_id],
            )?;
        } else {
            let json = serde_json::to_string(&updated)?;
            tx.execute(
                "UPDATE music_genre_overrides SET genre_ids_json = ?3, updated_at = ?4
                 WHERE target_kind = ?1 AND target_id = ?2",
                params![target_kind, target_id, json, now],
            )?;
        }
    }
    Ok(())
}

pub fn delete_genre(
    db: &TwilightDb,
    id: &str,
    replacement_id: Option<&str>,
) -> DbResult<bool> {
    let now = now_epoch_ms();
    let rep = replacement_id.map(str::trim).filter(|s| !s.is_empty());

    db.write(|tx| {
        if !genre_exists(tx, id)? {
            return Ok(false);
        }
        if let Some(rep_id) = rep {
            if rep_id == id {
                return Err(DbError::invalid_arg(
                    "Replacement genre cannot be the same as the deleted genre",
                ));
            }
            if !genre_exists(tx, rep_id)? {
                return Err(DbError::NotFound(format!("replacement genre {rep_id}")));
            }

            // Re-point children of `id` to `rep_id` cycle-safely.
            let children: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id = ?1",
                )?;
                stmt.query_map(params![id], |r| r.get(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for child in children {
                if child != rep_id && !is_genre_reachable_conn(tx, &child, rep_id)? {
                    tx.execute(
                        "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                        params![rep_id, child],
                    )?;
                }
            }

            tx.execute(
                "UPDATE music_genre_aliases SET genre_id = ?2 WHERE genre_id = ?1",
                params![id, rep_id],
            )?;
            tx.execute(
                "UPDATE music_genre_scoped_aliases SET genre_id = ?2, user_modified = 1 WHERE genre_id = ?1",
                params![id, rep_id],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO music_genre_entity_links(target_key, genre_id, source, updated_at)
                 SELECT target_key, ?2, source, ?3 FROM music_genre_entity_links WHERE genre_id = ?1",
                params![id, rep_id, now],
            )?;
            tx.execute(
                "DELETE FROM music_genre_entity_links WHERE genre_id = ?1",
                params![id],
            )?;
        }

        rewrite_overrides_for_removed_genre(tx, id, rep, now)?;

        let deleted = tx.execute("DELETE FROM music_genres WHERE id = ?1", params![id])?;
        if deleted > 0 {
            bump_browse_revision_tx(tx, "genres", now)?;
        }
        Ok(deleted > 0)
    })
}

pub fn merge_genres(
    db: &TwilightDb,
    source_id: &str,
    target_id: &str,
) -> DbResult<GenreNode> {
    if source_id == target_id {
        return Err(DbError::invalid_arg("Cannot merge a genre into itself"));
    }
    let now = now_epoch_ms();

    db.write(|tx| {
        let source = load_genre_node_conn(tx, source_id)?;
        if !genre_exists(tx, target_id)? {
            return Err(DbError::NotFound(format!("target genre {target_id}")));
        }

        // Preserve source's names as aliases pointing to target so raw tags resolve seamlessly.
        for alias_raw in [source.name.as_str(), source.name_en.as_str(), source.slug.as_str()] {
            let norm = normalize_genre_token(alias_raw);
            if !norm.is_empty() {
                tx.execute(
                    "INSERT INTO music_genre_aliases(alias, genre_id) VALUES (?1, ?2)
                     ON CONFLICT(alias) DO UPDATE SET genre_id = excluded.genre_id",
                    params![norm, target_id],
                )?;
            }
        }

        // Migrate aliases, scoped aliases, entity links, and overrides.
        tx.execute(
            "UPDATE music_genre_aliases SET genre_id = ?2 WHERE genre_id = ?1",
            params![source_id, target_id],
        )?;
        tx.execute(
            "UPDATE music_genre_scoped_aliases SET genre_id = ?2, user_modified = 1 WHERE genre_id = ?1",
            params![source_id, target_id],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO music_genre_entity_links(target_key, genre_id, source, updated_at)
             SELECT target_key, ?2, source, ?3 FROM music_genre_entity_links WHERE genre_id = ?1",
            params![source_id, target_id, now],
        )?;
        tx.execute(
            "DELETE FROM music_genre_entity_links WHERE genre_id = ?1",
            params![source_id],
        )?;
        rewrite_overrides_for_removed_genre(tx, source_id, Some(target_id), now)?;

        // Migrate outgoing child edges (source -> child) to (target -> child) cycle-safely.
        for child in &source.child_ids {
            if child != target_id && !is_genre_reachable_conn(tx, child, target_id)? {
                tx.execute(
                    "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                    params![target_id, child],
                )?;
            }
        }
        // Migrate incoming parent edges (parent -> source) to (parent -> target) cycle-safely.
        for parent in &source.parent_ids {
            if parent != target_id && !is_genre_reachable_conn(tx, target_id, parent)? {
                tx.execute(
                    "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                    params![parent, target_id],
                )?;
            }
        }

        tx.execute("DELETE FROM music_genres WHERE id = ?1", params![source_id])?;
        tx.execute(
            "UPDATE music_genres SET user_modified = 1, updated_at = ?2 WHERE id = ?1",
            params![target_id, now],
        )?;
        bump_browse_revision_tx(tx, "genres", now)?;
        load_genre_node_conn(tx, target_id)
    })
}

fn count_raw_token_occurrences(conn: &Connection, provider: &str, normalized: &str) -> DbResult<usize> {
    let mut stmt = conn.prepare_cached("SELECT source, genre FROM tracks WHERE genre <> ''")?;
    let mut count = 0usize;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (src, genre_raw) = row?;
        let eff_provider = if src.trim().is_empty() { "local" } else { src.trim() };
        if !provider.eq_ignore_ascii_case(eff_provider) {
            continue;
        }
        if split_genre_values(&genre_raw)
            .iter()
            .any(|tok| normalize_genre_token(tok) == normalized)
        {
            count += 1;
        }
    }
    Ok(count)
}

pub fn map_scoped_alias(
    db: &TwilightDb,
    provider: &str,
    raw_value: &str,
    genre_id: Option<&str>,
    ignored: bool,
) -> DbResult<GenreUnmappedItem> {
    let trimmed_raw = raw_value.trim();
    if trimmed_raw.is_empty() {
        return Err(DbError::invalid_arg("Genre alias raw value cannot be empty"));
    }
    let normalized = normalize_genre_token(trimmed_raw);
    if normalized.is_empty() {
        return Err(DbError::invalid_arg("Genre alias raw value cannot be empty"));
    }
    let eff_provider = if provider.trim().is_empty() {
        "local"
    } else {
        provider.trim()
    };
    let effective_genre_id = if ignored {
        None
    } else {
        genre_id.map(str::trim).filter(|s| !s.is_empty())
    };
    let now = now_epoch_ms();

    db.write(|tx| {
        if let Some(gid) = effective_genre_id
            && !genre_exists(tx, gid)?
        {
            return Err(DbError::NotFound(format!("genre {gid}")));
        }

        // Drop the old denormalized mirror only if this token actually had a scoped row.
        tx.execute("DELETE FROM music_genre_aliases WHERE alias=?1 AND EXISTS(SELECT 1 FROM music_genre_scoped_aliases WHERE normalized=?1 AND genre_id=music_genre_aliases.genre_id)",[&normalized])?;
        if !ignored && effective_genre_id.is_none() {
            tx.execute("DELETE FROM music_genre_scoped_aliases WHERE provider=?1 AND normalized=?2",params![eff_provider,normalized])?;
        } else {
        tx.execute(
            "INSERT INTO music_genre_scoped_aliases(
                provider, normalized, raw_value, genre_id, ignored, normalization_version, user_modified
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 1)
             ON CONFLICT(provider, normalized) DO UPDATE SET
                raw_value = excluded.raw_value,
                genre_id = excluded.genre_id,
                ignored = excluded.ignored,
                user_modified = 1",
            params![
                eff_provider,
                normalized,
                trimmed_raw,
                effective_genre_id,
                i64::from(ignored),
            ],
        )?;

        }

        bump_browse_revision_tx(tx, "genres", now)?;
        let occurrence_count = count_raw_token_occurrences(tx, eff_provider, &normalized)?.max(1);
        Ok(GenreUnmappedItem {
            provider: eff_provider.to_string(),
            normalized,
            raw_value: trimmed_raw.to_string(),
            ignored,
            occurrence_count,
        })
    })
}

pub fn create_and_map_alias(
    db: &TwilightDb,
    provider: &str,
    raw_value: &str,
    name: &str,
    name_en: &str,
    parent_id: Option<&str>,
) -> DbResult<GenreNode> {
    let trimmed_raw = raw_value.trim();
    let trimmed_name = name.trim();
    if trimmed_raw.is_empty() {
        return Err(DbError::invalid_arg("Genre alias raw value cannot be empty"));
    }
    if trimmed_name.is_empty() {
        return Err(DbError::invalid_arg("Genre name cannot be empty"));
    }
    let normalized = normalize_genre_token(trimmed_raw);
    if normalized.is_empty() {
        return Err(DbError::invalid_arg("Genre alias raw value cannot be empty"));
    }
    let eff_provider = if provider.trim().is_empty() {
        "local"
    } else {
        provider.trim()
    };
    let trimmed_en = name_en.trim();
    let norm_parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
    let now = now_epoch_ms();

    db.write(|tx| {
        if let Some(pid) = norm_parent
            && !genre_exists(tx, pid)?
        {
            return Err(DbError::NotFound(format!("parent genre {pid}")));
        }

        let (slug, id) = allocate_unique_slug_and_id(tx, trimmed_name, trimmed_en)?;
        tx.execute(
            "INSERT INTO music_genres(
                id, slug, name, name_en, is_builtin, description, dictionary_version, user_modified, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 0, '', 0, 1, ?5, ?5)",
            params![id, slug, trimmed_name, trimmed_en, now],
        )?;

        if let Some(pid) = norm_parent {
            if pid == id || is_genre_reachable_conn(tx, &id, pid)? {
                return Err(DbError::invalid_arg(format!(
                    "Setting parent {pid} for {id} would create a cycle"
                )));
            }
            tx.execute(
                "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
                params![pid, id],
            )?;
        }

        tx.execute(
            "INSERT INTO music_genre_scoped_aliases(
                provider, normalized, raw_value, genre_id, ignored, normalization_version, user_modified
             ) VALUES (?1, ?2, ?3, ?4, 0, 1, 1)
             ON CONFLICT(provider, normalized) DO UPDATE SET
                raw_value = excluded.raw_value,
                genre_id = excluded.genre_id,
                ignored = 0,
                user_modified = 1",
            params![eff_provider, normalized, trimmed_raw, id],
        )?;
        bump_browse_revision_tx(tx, "genres", now)?;
        load_genre_node_conn(tx, &id)
    })
}

fn target_entity_link_key(target_kind: &str, target_id: &str) -> String {
    if target_kind == "source" {
        build_target_key("entity", "track", target_id)
    } else {
        build_target_key("entity", "release", target_id)
    }
}

fn compute_target_evidence_and_selection_conn(
    conn: &Connection,
    target_kind: &str,
    target_id: &str,
) -> DbResult<(Vec<GenreEvidenceItem>, GenreSelection)> {
    let mut evidence: Vec<GenreEvidenceItem> = {
        let mut stmt = conn.prepare(
            "SELECT target_kind, target_id, evidence_key, provider, origin, provenance, values_json
             FROM music_genre_evidence
             WHERE target_kind = ?1 AND target_id = ?2
             ORDER BY origin ASC, provider ASC, evidence_key ASC",
        )?;
        stmt.query_map(params![target_kind, target_id], |r| {
            Ok(GenreEvidenceItem {
                target_kind: r.get(0)?,
                target_id: r.get(1)?,
                evidence_key: r.get(2)?,
                provider: r.get(3)?,
                origin: r.get(4)?,
                provenance: r.get(5)?,
                values_json: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?
    };

    // Derive live "source" evidence from tracks.genre (or album's tracks).
    if target_kind == "source" {
        let track_row: Option<(String, String)> = conn
            .query_row(
                "SELECT source, genre FROM tracks WHERE id = ?1",
                params![target_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((source, genre_raw)) = track_row {
            let tokens = split_genre_values(&genre_raw);
            if !tokens.is_empty() && !evidence.iter().any(|e| e.evidence_key == "live:track-genre")
            {
                let provider = if source.trim().is_empty() {
                    "local".to_string()
                } else {
                    source
                };
                evidence.push(GenreEvidenceItem {
                    target_kind: target_kind.to_string(),
                    target_id: target_id.to_string(),
                    evidence_key: "live:track-genre".to_string(),
                    provider,
                    origin: "source".to_string(),
                    provenance: "tracks.genre".to_string(),
                    values_json: serde_json::to_string(&tokens)?,
                });
            }
        }
    } else {
        // target_kind == "collection" (album_key)
        let mut stmt = conn.prepare("SELECT source,genre FROM tracks WHERE (album_key=?1 OR album_key IN (SELECT canonical_album_key FROM album_key_aliases WHERE alias_key=?1)) AND genre<>'' ORDER BY rowid_seq")?;
        let mut grouped: BTreeMap<String,Vec<String>> = BTreeMap::new();
        for row in stmt.query_map([target_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))? {
            let (provider,raw) = row?;
            let values = grouped.entry(if provider.is_empty() { "local".into() } else { provider }).or_default();
            for token in split_genre_values(&raw) {
                if !values.iter().any(|v|normalize_genre_token(v)==normalize_genre_token(&token)) { values.push(token); }
            }
        }
        for (provider,tokens) in grouped {
            let key = if provider=="local" { "live:album-genre".to_owned() } else { format!("live:album-genre:{provider}") };
            if !tokens.is_empty() && !evidence.iter().any(|e|e.evidence_key==key) {
                evidence.push(GenreEvidenceItem {target_kind:target_kind.into(),target_id:target_id.into(),evidence_key:key,
                    provider,origin:"source".into(),provenance:"albums.tracks.genre".into(),values_json:serde_json::to_string(&tokens)?});
            }
        }
    }

    let target = GenreTarget {
        target_kind: target_kind.to_string(),
        target_id: target_id.to_string(),
    };

    // Check explicit override first.
    let override_json: Option<String> = conn
        .query_row(
            "SELECT genre_ids_json FROM music_genre_overrides
             WHERE target_kind = ?1 AND target_id = ?2",
            params![target_kind, target_id],
            |r| r.get(0),
        )
        .optional()?;

    if let Some(raw) = override_json {
        let genre_ids: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        return Ok((
            evidence,
            GenreSelection {
                target,
                genre_ids,
                overridden: true,
            },
        ));
    }

    // Auto-resolve from entity links + evidence values.
    let mut genre_ids = Vec::new();
    let mut seen_ids = HashSet::new();

    let mut link_keys = vec![
        target_entity_link_key(target_kind, target_id),
        target_id.to_string(),
    ];
    if target_kind == "source" {
        link_keys.push(build_target_key("entity", "recording", target_id));
        if let Some(rec_key) = conn
            .query_row(
                "SELECT recording_key FROM tracks WHERE id = ?1",
                params![target_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            link_keys.push(build_target_key("entity", "recording", &rec_key));
        }
    }
    let keys_json = serde_json::to_string(&link_keys)?;
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT genre_id FROM music_genre_entity_links
             WHERE target_key IN (SELECT value FROM json_each(?1))
             ORDER BY genre_id ASC",
        )?;
        for row in stmt.query_map(params![keys_json], |r| r.get::<_, String>(0))? {
            let gid = row?;
            if seen_ids.insert(gid.clone()) {
                genre_ids.push(gid);
            }
        }
    }

    let aliases = GenreAliases::load(conn)?;
    for item in &evidence {
        let values = evidence_values(&item.values_json)?;
        for val in values {
            let norm = normalize_genre_token(&val);
            if let Some(gid) = aliases.mapped(&item.provider,&norm)
                && seen_ids.insert(gid.clone())
            {
                genre_ids.push(gid.clone());
            }
        }
    }

    Ok((
        evidence,
        GenreSelection {
            target,
            genre_ids,
            overridden: false,
        },
    ))
}

pub fn get_target_evidence(
    db: &TwilightDb,
    target_kind: &str,
    target_id: &str,
) -> DbResult<(Vec<GenreEvidenceItem>, GenreSelection)> {
    let kind = validate_target_kind(target_kind)?;
    let tid = target_id.trim();
    if tid.is_empty() {
        return Err(DbError::invalid_arg("Genre target_id cannot be empty"));
    }
    db.read(|conn| compute_target_evidence_and_selection_conn(conn, kind, tid))
}

pub fn set_target_override(
    db: &TwilightDb,
    target_kind: &str,
    target_id: &str,
    genre_ids: Option<&[String]>,
) -> DbResult<GenreSelection> {
    let kind = validate_target_kind(target_kind)?;
    let tid = target_id.trim();
    if tid.is_empty() {
        return Err(DbError::invalid_arg("Genre target_id cannot be empty"));
    }
    let link_key = target_entity_link_key(kind, tid);
    let now = now_epoch_ms();

    db.write(|tx| {
        if let Some(raw_ids) = genre_ids {
            let ids = dedup_preserve_order(raw_ids);
            for gid in &ids {
                if !genre_exists(tx, gid)? {
                    return Err(DbError::NotFound(format!("genre {gid}")));
                }
            }
            let json = serde_json::to_string(&ids)?;
            tx.execute(
                "INSERT INTO music_genre_overrides(target_kind, target_id, genre_ids_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(target_kind, target_id) DO UPDATE SET
                    genre_ids_json = excluded.genre_ids_json,
                    updated_at = excluded.updated_at",
                params![kind, tid, json, now],
            )?;
            tx.execute(
                "DELETE FROM music_genre_entity_links WHERE target_key = ?1 AND source = 'override'",
                params![link_key],
            )?;
            for gid in &ids {
                tx.execute(
                    "INSERT INTO music_genre_entity_links(target_key, genre_id, source, updated_at)
                     VALUES (?1, ?2, 'override', ?3)
                     ON CONFLICT(target_key, genre_id) DO UPDATE SET
                        source = 'override',
                        updated_at = excluded.updated_at",
                    params![link_key, gid, now],
                )?;
            }
            bump_browse_revision_tx(tx, "genres", now)?;
            Ok(GenreSelection {
                target: GenreTarget {
                    target_kind: kind.to_string(),
                    target_id: tid.to_string(),
                },
                genre_ids: ids,
                overridden: true,
            })
        } else {
            tx.execute(
                "DELETE FROM music_genre_overrides WHERE target_kind = ?1 AND target_id = ?2",
                params![kind, tid],
            )?;
            tx.execute(
                "DELETE FROM music_genre_entity_links WHERE target_key = ?1 AND source = 'override'",
                params![link_key],
            )?;
            bump_browse_revision_tx(tx, "genres", now)?;
            let (_, selection) = compute_target_evidence_and_selection_conn(tx, kind, tid)?;
            Ok(selection)
        }
    })
}

pub fn resolve_track_ids_for_genre(
    db: &TwilightDb,
    genre_id_or_name: &str,
    include_descendants: bool,
) -> DbResult<Vec<String>> {
    db.read(|conn| {
        let (genre_ids, tokens) =
            resolve_genre_match_scope_conn(conn, genre_id_or_name, include_descendants)?;
        if genre_ids.is_empty() && tokens.is_empty() {
            return Ok(Vec::new());
        }
        let matching_raw_genres = matching_raw(conn,&genre_ids,&tokens)?;
        let genre_ids_json = serde_json::to_string(&genre_ids)?;
        let raw_genres_json = serde_json::to_string(&matching_raw_genres)?;

        let mut stmt = conn.prepare(
            "SELECT t.id FROM tracks t
             WHERE (
                 EXISTS (
                     SELECT 1 FROM music_genre_overrides mgo
                     JOIN json_each(mgo.genre_ids_json) je
                     WHERE mgo.target_kind = 'source' AND mgo.target_id = t.id
                       AND je.value IN (SELECT value FROM json_each(?1))
                 )
                 OR (
                     NOT EXISTS (
                         SELECT 1 FROM music_genre_overrides mgo
                         WHERE mgo.target_kind = 'source' AND mgo.target_id = t.id
                     )
                     AND (
                         EXISTS (
                             SELECT 1 FROM music_genre_entity_links mgel
                             WHERE mgel.genre_id IN (SELECT value FROM json_each(?1))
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
                         OR (t.source,t.genre) IN (SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') FROM json_each(?2))
                     )
                 )
             )
             ORDER BY t.sort_title_blob ASC, t.id ASC",
        )?;
        let ids = stmt
            .query_map(params![genre_ids_json, raw_genres_json], |r| {
                r.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    })
}

#[path="genre_browse/mod.rs"] pub mod browse;
