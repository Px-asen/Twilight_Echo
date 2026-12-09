//! Library Inbox decision persistence (`library_inbox_decisions`) with optimistic `'inbox'` revision checking
//! and one-time migration from legacy `app_kv_domains(domain = 'core:inbox')`.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::{DbError, DbResult};
use crate::library::{bump_browse_revision_tx, get_browse_revision_conn, now_epoch_ms};
use crate::pool::TwilightDb;

pub const INBOX_DECISION_LIMIT: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InboxKind {
    #[default]
    Cover,
    Tags,
    Enrichment,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InboxStatus {
    #[default]
    Pending,
    Ignored,
    Done,
}

impl InboxStatus {
    pub fn as_db_str(self) -> Option<&'static str> {
        match self {
            Self::Pending => None,
            Self::Ignored => Some("ignored"),
            Self::Done => Some("done"),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ignored" => Some(Self::Ignored),
            "done" => Some(Self::Done),
            "pending" => Some(Self::Pending),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxDecisionRow {
    pub issue_key: String,
    pub fingerprint: String,
    pub status: InboxStatus,
    pub order_seq: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxDecisionUpsert {
    pub issue_key: String,
    pub fingerprint: String,
    pub status: InboxStatus,
    pub order_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InboxRevisionState {
    pub revision: i64,
    pub decisions: HashMap<String, InboxDecisionRow>,
}

#[derive(Debug, Deserialize)]
struct LegacyInboxEntry {
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    order: i64,
}

fn migrate_legacy_kv_inbox_if_needed(tx: &Transaction<'_>, now: i64) -> DbResult<()> {
    let existing_count: i64 =
        tx.query_row("SELECT count(*) FROM library_inbox_decisions", [], |r| {
            r.get(0)
        })?;
    if existing_count > 0 {
        return Ok(());
    }
    let payload: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain = 'core:inbox'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(payload) = payload else {
        return Ok(());
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, LegacyInboxEntry>>(&payload) else {
        return Ok(());
    };
    if map.is_empty() {
        return Ok(());
    }
    let mut entries: Vec<(String, LegacyInboxEntry)> = map.into_iter().collect();
    entries.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.0.cmp(&b.0)));

    let mut stmt = tx.prepare(
        "INSERT OR IGNORE INTO library_inbox_decisions(issue_key, fingerprint, status, order_seq, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut inserted = 0usize;
    for (issue_key, entry) in entries {
        if inserted >= INBOX_DECISION_LIMIT {
            break;
        }
        let Some(status) = InboxStatus::parse(&entry.status).and_then(InboxStatus::as_db_str)
        else {
            continue;
        };
        if issue_key.trim().is_empty() {
            continue;
        }
        stmt.execute(params![
            issue_key,
            entry.fingerprint,
            status,
            entry.order,
            now
        ])?;
        inserted += 1;
    }
    if inserted > 0 {
        bump_browse_revision_tx(tx, "inbox", now)?;
    }
    Ok(())
}

fn load_decisions_map(conn: &rusqlite::Connection) -> DbResult<HashMap<String, InboxDecisionRow>> {
    let mut stmt = conn.prepare(
        "SELECT issue_key, fingerprint, status, order_seq, updated_at
         FROM library_inbox_decisions
         ORDER BY order_seq ASC, issue_key ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let status_raw: String = r.get(2)?;
        Ok(InboxDecisionRow {
            issue_key: r.get(0)?,
            fingerprint: r.get(1)?,
            status: InboxStatus::parse(&status_raw).unwrap_or(InboxStatus::Ignored),
            order_seq: r.get(3)?,
            updated_at: r.get(4)?,
        })
    })?;
    let mut decisions = HashMap::new();
    for row in rows {
        let row = row?;
        decisions.insert(row.issue_key.clone(), row);
    }
    Ok(decisions)
}

pub fn load_decisions(db: &TwilightDb) -> DbResult<InboxRevisionState> {
    let now = now_epoch_ms();
    // Ensure one-time legacy migration runs if needed before reading.
    let needs_migration = db.read(|conn| {
        let count: i64 =
            conn.query_row("SELECT count(*) FROM library_inbox_decisions", [], |r| {
                r.get(0)
            })?;
        if count > 0 {
            return Ok(false);
        }
        let has_legacy: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM app_kv_domains WHERE domain = 'core:inbox')",
            [],
            |r| r.get(0),
        )?;
        Ok(has_legacy)
    })?;
    if needs_migration {
        db.write(|tx| migrate_legacy_kv_inbox_if_needed(tx, now))?;
    }

    db.read(|conn| {
        let revision = get_browse_revision_conn(conn, "inbox")?;
        let decisions = load_decisions_map(conn)?;
        Ok(InboxRevisionState {
            revision,
            decisions,
        })
    })
}

pub fn write_decisions(
    db: &TwilightDb,
    expected_revision: Option<i64>,
    upserts: &[InboxDecisionUpsert],
    deletes: &[String],
    now: i64,
) -> DbResult<InboxRevisionState> {
    write_decisions_checked(db, expected_revision, None, upserts, deletes, now)
}

/// The source files workbench captures a library revision together with its issues.
/// Older maintenance callers keep their existing decision-only revision contract.
pub fn write_file_decisions(
    db: &TwilightDb,
    expected_revision: i64,
    library_revision: i64,
    upserts: &[InboxDecisionUpsert],
    now: i64,
) -> DbResult<InboxRevisionState> {
    write_decisions_checked(
        db,
        Some(expected_revision),
        Some(library_revision),
        upserts,
        &[],
        now,
    )
}

fn write_decisions_checked(
    db: &TwilightDb,
    expected_revision: Option<i64>,
    library_revision: Option<i64>,
    upserts: &[InboxDecisionUpsert],
    deletes: &[String],
    now: i64,
) -> DbResult<InboxRevisionState> {
    if now < 0 {
        return Err(DbError::invalid_arg("invalid timestamp"));
    }
    db.write(|tx| {
        migrate_legacy_kv_inbox_if_needed(tx, now)?;
        if let Some(expected) = library_revision {
            let actual = get_browse_revision_conn(tx, "library")?;
            if expected != actual {
                return Err(DbError::StaleRevision { expected, actual });
            }
        }
        let actual = get_browse_revision_conn(tx, "inbox")?;
        if let Some(expected) = expected_revision
            && expected != actual
        {
            return Err(DbError::StaleRevision { expected, actual });
        }

        for key in deletes {
            if !key.trim().is_empty() {
                tx.execute(
                    "DELETE FROM library_inbox_decisions WHERE issue_key = ?1",
                    params![key],
                )?;
            }
        }

        for item in upserts {
            if item.issue_key.trim().is_empty() {
                return Err(DbError::invalid_arg("inbox issue_key cannot be empty"));
            }
            match item.status.as_db_str() {
                None => {
                    tx.execute(
                        "DELETE FROM library_inbox_decisions WHERE issue_key = ?1",
                        params![item.issue_key],
                    )?;
                }
                Some(status) => {
                    tx.execute(
                        "INSERT INTO library_inbox_decisions(issue_key, fingerprint, status, order_seq, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(issue_key) DO UPDATE SET
                            fingerprint = excluded.fingerprint,
                            status = excluded.status,
                            order_seq = excluded.order_seq,
                            updated_at = excluded.updated_at",
                        params![
                            item.issue_key,
                            item.fingerprint,
                            status,
                            item.order_seq,
                            now,
                        ],
                    )?;
                }
            }
        }

        // Enforce 20,000 entry cap (evict lowest order_seq / oldest entries if exceeded).
        let total: usize =
            tx.query_row("SELECT count(*) FROM library_inbox_decisions", [], |r| {
                r.get(0)
            })?;
        if total > INBOX_DECISION_LIMIT {
            let excess = total - INBOX_DECISION_LIMIT;
            tx.execute(
                "DELETE FROM library_inbox_decisions
                 WHERE issue_key IN (
                     SELECT issue_key FROM library_inbox_decisions
                     ORDER BY order_seq ASC, updated_at ASC, issue_key ASC
                     LIMIT ?1
                 )",
                params![excess],
            )?;
        }

        let next_rev = bump_browse_revision_tx(tx, "inbox", now)?;
        let decisions = load_decisions_map(tx)?;
        Ok(InboxRevisionState {
            revision: next_rev,
            decisions,
        })
    })
}

pub fn clear_ignored_decisions(
    db: &TwilightDb,
    expected_revision: Option<i64>,
    now: i64,
) -> DbResult<InboxRevisionState> {
    if now < 0 {
        return Err(DbError::invalid_arg("invalid timestamp"));
    }
    db.write(|tx| {
        migrate_legacy_kv_inbox_if_needed(tx, now)?;
        let actual = get_browse_revision_conn(tx, "inbox")?;
        if let Some(expected) = expected_revision
            && expected != actual
        {
            return Err(DbError::StaleRevision { expected, actual });
        }
        tx.execute(
            "DELETE FROM library_inbox_decisions WHERE status = 'ignored'",
            [],
        )?;
        let next_rev = bump_browse_revision_tx(tx, "inbox", now)?;
        let decisions = load_decisions_map(tx)?;
        Ok(InboxRevisionState {
            revision: next_rev,
            decisions,
        })
    })
}

/// Filter and pagination query for the cross-entity Identity Review Inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxQuery {
    pub kind: Option<String>,
    pub state: Option<String>,
    pub unresolved_only: bool,
    pub offset: usize,
    pub limit: usize,
}

impl Default for IdentityInboxQuery {
    fn default() -> Self {
        Self {
            kind: None,
            state: None,
            unresolved_only: false,
            offset: 0,
            limit: 50,
        }
    }
}

/// Representative active catalog source sample displayed alongside an inbox entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxSample {
    pub provider: String,
    pub title: String,
    pub album: String,
}

/// One aggregated catalog entity entry in the Identity Review Inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxItem {
    pub entity_id: String,
    pub kind: String,
    pub name: String,
    pub subtitle: String,
    pub link_state: Option<String>,
    pub candidate_count: usize,
    pub sample: Option<IdentityInboxSample>,
}

/// Paginated cross-entity Identity Review Inbox result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxPage {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<IdentityInboxItem>,
}

const ACTIVE_CATALOG_SOURCE_PREDICATE: &str = "s.availability <> 'missing'
    AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id = s.id)
    AND (
        s.provider <> 'local'
        OR (
            EXISTS(SELECT 1 FROM tracks t WHERE t.id = s.track_id)
            AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id = s.track_id)
        )
    )";

/// Queries active catalog entities that have metadata identity candidates awaiting review.
pub fn query_identity_inbox(
    db: &TwilightDb,
    query: &IdentityInboxQuery,
) -> DbResult<IdentityInboxPage> {
    use rusqlite::{params_from_iter, types::Value as SqlValue};

    let limit = query.limit.clamp(1, 100);
    let offset = query.offset.min(i64::MAX as usize);

    let mut where_parts: Vec<String> = vec![format!(
        "EXISTS(
            SELECT 1
            FROM catalog_native_entity_sources b
            JOIN catalog_sources s ON s.id = b.source_id
            WHERE b.entity_id = e.id AND {ACTIVE_CATALOG_SOURCE_PREDICATE}
        )"
    )];
    let mut filter_params: Vec<SqlValue> = Vec::new();

    match query.state.as_deref().map(str::trim) {
        None | Some("") => {
            where_parts.push("c.state = ?".to_string());
            filter_params.push(SqlValue::Text("candidate".to_string()));
        }
        Some(s) if s.eq_ignore_ascii_case("all") => {}
        Some(s) => {
            where_parts.push("c.state = ?".to_string());
            filter_params.push(SqlValue::Text(s.to_ascii_lowercase()));
        }
    }

    if let Some(kind) = query
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty() && !k.eq_ignore_ascii_case("all"))
    {
        where_parts.push("e.kind = ?".to_string());
        filter_params.push(SqlValue::Text(kind.to_ascii_lowercase()));
    }

    if query.unresolved_only {
        where_parts.push("(l.state IS NULL OR l.state <> 'confirmed')".to_string());
    }

    let from_where = format!(
        "FROM metadata_identity_candidates c
         JOIN catalog_entities e ON e.id = c.entity_id
         LEFT JOIN metadata_identity_links l ON l.entity_id = e.id AND l.kind = e.kind
         WHERE {}",
        where_parts.join(" AND ")
    );

    let count_sql = format!("SELECT COUNT(DISTINCT c.entity_id) {from_where}");
    let page_sql = format!(
        "SELECT
            e.id,
            e.kind,
            e.title,
            e.artist,
            l.state,
            COUNT(c.id) AS candidate_count,
            (SELECT json_object(
                'provider', s.provider,
                'title', COALESCE(json_extract(s.payload, '$.title'), ''),
                'album', COALESCE(json_extract(s.payload, '$.album'), '')
             )
             FROM catalog_native_entity_sources b
             JOIN catalog_sources s ON s.id = b.source_id
             WHERE b.entity_id = e.id AND {ACTIVE_CATALOG_SOURCE_PREDICATE}
             ORDER BY s.id ASC
             LIMIT 1) AS sample_json
         {from_where}
         GROUP BY e.id, e.kind, e.title, e.artist, l.state
         ORDER BY candidate_count DESC, e.id ASC
         LIMIT ? OFFSET ?"
    );

    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let total: usize = tx
            .query_row(&count_sql, params_from_iter(filter_params.iter()), |r| {
                r.get::<_, i64>(0)
            })?
            .max(0) as usize;

        let mut page_params = filter_params.clone();
        page_params.push(SqlValue::Integer(limit as i64));
        page_params.push(SqlValue::Integer(offset as i64));

        let mut stmt = tx.prepare(&page_sql)?;
        let rows = stmt.query_map(params_from_iter(page_params), |r| {
            let sample_raw: Option<String> = r.get(6)?;
            let sample = sample_raw
                .as_deref()
                .and_then(|raw| serde_json::from_str::<IdentityInboxSample>(raw).ok());
            Ok(IdentityInboxItem {
                entity_id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
                subtitle: r.get(3)?,
                link_state: r.get(4)?,
                candidate_count: r.get::<_, i64>(5)?.max(0) as usize,
                sample,
            })
        })?;
        let items = rows.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        tx.commit()?;
        Ok(IdentityInboxPage {
            total,
            offset,
            items,
        })
    })
}
