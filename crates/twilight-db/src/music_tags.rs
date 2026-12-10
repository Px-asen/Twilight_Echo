//! Personal labels refer to exact catalog entities. Identity confirmation can group playable
//! recordings on read, but never moves or broadens the saved membership.
use std::collections::{HashMap, HashSet};

use crate::{
    error::{DbError, DbResult},
    library::{bump_browse_revision_tx, now_epoch_ms},
    personal::build_target_key,
    pool::TwilightDb,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub name_revision: i64,
    pub members_revision: i64,
    pub member_count: usize,
    pub updated_at: i64,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub tags_revision: i64,
    pub catalog_revision: i64,
    pub content_revision: i64,
    pub link_revision: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub offset: usize,
    pub total: usize,
    pub items: Vec<T>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub source_count: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub recording_id: String,
    pub title: String,
    pub artist: String,
    pub source_id: String,
    pub provider: String,
    pub source_count: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDetail {
    pub tag: Tag,
    pub members: Page<Member>,
    pub recordings: Page<Recording>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub token: Token,
    pub assigned: Page<Tag>,
    pub list: Option<Page<Tag>>,
    pub selected: Option<TagDetail>,
    pub retained: Option<Tag>,
}
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub assigned: usize,
    pub list: Option<usize>,
    pub selected: Option<String>,
    pub members: usize,
    pub recordings: usize,
    pub retained: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mutation {
    Create {
        name: String,
        tags_revision: i64,
    },
    Rename {
        id: String,
        name: String,
        name_revision: i64,
    },
    Delete {
        id: String,
        name_revision: i64,
        members_revision: i64,
    },
    Member {
        id: String,
        present: bool,
        members_revision: i64,
    },
    SetColor {
        id: String,
        color: Option<String>,
    },
    Merge {
        source_id: String,
        target_id: String,
    },
}
pub const PAGE_SIZE: usize = 12;
#[path = "remote_tags.rs"]
mod remote;
pub use remote::remote_operation;

fn token(c: &Connection) -> DbResult<Token> {
    Ok(c.query_row("SELECT COALESCE(MAX(CASE WHEN scope='tags' THEN revision END),0),COALESCE(MAX(CASE WHEN scope='catalog' THEN revision END),0),
 COALESCE(MAX(CASE WHEN scope='library' THEN revision END),0),COALESCE(MAX(CASE WHEN scope='tagLinks' THEN revision END),0)
 FROM browse_revisions WHERE scope IN ('tags','catalog','library','tagLinks')",[],|r|Ok(Token{tags_revision:r.get(0)?,catalog_revision:r.get(1)?,content_revision:r.get(2)?,link_revision:r.get(3)?}))?)
}
pub fn current_token(db: &TwilightDb) -> DbResult<Token> {
    db.read(token)
}
fn same(expected: i64, actual: i64) -> DbResult<()> {
    if expected != actual {
        return Err(DbError::StaleRevision { expected, actual });
    }
    Ok(())
}
fn fence(expected: &Token, actual: &Token) -> DbResult<()> {
    same(expected.tags_revision, actual.tags_revision)?;
    same(expected.catalog_revision, actual.catalog_revision)?;
    same(expected.content_revision, actual.content_revision)?;
    same(expected.link_revision, actual.link_revision)
}
fn entity(c: &Connection, id: &str) -> DbResult<String> {
    let kind:Option<String>=c.query_row("SELECT kind FROM catalog_entities WHERE id=? AND identity='source' AND kind IN ('recording','release','artist','work')",[id],|r|r.get(0)).optional()?;
    kind.map(|kind| build_target_key("entity", &kind, id))
        .ok_or_else(|| DbError::invalid_arg("请选择具体歌曲、专辑发行版、人物或作品后添加标签"))
}
// ECMAScript WhiteSpace + LineTerminator (NEL is not one; BOM is).
fn ws(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
pub fn name_value(raw: &str) -> DbResult<(String, String)> {
    let display = raw
        .nfkc()
        .collect::<String>()
        .split(ws)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if display.is_empty() || raw.contains('\0') || raw.encode_utf16().count() > 80 {
        return Err(DbError::invalid_arg(
            "标签名称不能为空，且不能超过 80 个字符",
        ));
    }
    Ok((display.clone(), display.to_lowercase()))
}
pub fn validate_color(color: Option<&str>) -> DbResult<Option<String>> {
    let Some(raw) = color else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() != 7
        || bytes[0] != b'#'
        || !bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
    {
        return Err(DbError::invalid_arg("标签颜色必须为 #RRGGBB 十六进制格式"));
    }
    Ok(Some(trimmed.to_ascii_lowercase()))
}

const COLS: &str = "t.id,t.display_name,t.name_revision,t.members_revision,(SELECT count(*) FROM personal_tag_assignments m WHERE m.tag_id=t.id),t.updated_at,t.color";
fn decode(r: &rusqlite::Row<'_>) -> rusqlite::Result<Tag> {
    Ok(Tag {
        id: r.get(0)?,
        name: r.get(1)?,
        name_revision: r.get(2)?,
        members_revision: r.get(3)?,
        member_count: r.get(4)?,
        updated_at: r.get(5)?,
        color: r.get(6)?,
    })
}
fn tag(c: &Connection, id: &str) -> DbResult<Tag> {
    c.query_row(
        &format!("SELECT {COLS} FROM personal_tags t WHERE id=?"),
        [id],
        decode,
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound("标签已不存在，请刷新后重试".into()))
}
fn unique(c: &Connection, norm: &str, except: &str) -> DbResult<()> {
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM personal_tags WHERE normalized_name=? AND id<>?)",
        params![norm, except],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(DbError::invalid_arg("已存在同名标签"));
    }
    Ok(())
}
fn tags(c: &Connection, key: Option<&str>, offset: usize) -> DbResult<Page<Tag>> {
    let from = if key.is_some() {
        "FROM personal_tags t JOIN personal_tag_assignments m ON m.tag_id=t.id WHERE m.target_key=?1"
    } else {
        "FROM personal_tags t WHERE ?1 IS NULL"
    };
    let total = c.query_row(&format!("SELECT count(*) {from}"), [key], |r| r.get(0))?;
    let mut stmt = c.prepare_cached(&format!(
        "SELECT {COLS} {from} ORDER BY t.normalized_name,t.id LIMIT ?2 OFFSET ?3"
    ))?;
    let items = stmt
        .query_map(params![key, PAGE_SIZE, offset], decode)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page {
        offset,
        total,
        items,
    })
}
fn detail(c: &Connection, id: &str, query: &Query) -> DbResult<TagDetail> {
    let tag = tag(c, id)?;
    let mut stmt = c.prepare_cached(include_str!("tag_members.sql"))?;
    let members = stmt
        .query_map(params![id, PAGE_SIZE, query.members], |r| {
            Ok(Member {
                id: r.get(0)?,
                kind: r.get(1)?,
                title: r.get(2)?,
                artist: r.get(3)?,
                source_count: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let recordings = recordings(c, id, query.recordings, PAGE_SIZE)?;
    Ok(TagDetail {
        members: Page {
            total: tag.member_count,
            items: members,
            offset: query.members,
        },
        tag,
        recordings,
    })
}
fn recordings(c: &Connection, id: &str, offset: usize, limit: usize) -> DbResult<Page<Recording>> {
    let cte = include_str!("tag_recordings.sql");
    let total = c.query_row(&format!("{cte} SELECT count(*) FROM selected"), [id], |r| {
        r.get(0)
    })?;
    let mut stmt=c.prepare_cached(&format!("{cte} SELECT recording,title,artist,id,provider,source_count FROM selected ORDER BY dedup_key,id LIMIT ?2 OFFSET ?3"))?;
    let items = stmt
        .query_map(params![id, limit, offset], |r| {
            Ok(Recording {
                recording_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                source_id: r.get(3)?,
                provider: r.get(4)?,
                source_count: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page {
        offset,
        total,
        items,
    })
}
/// The entity, collection and optional detail are read in one SQLite snapshot.
pub fn snapshot(
    db: &TwilightDb,
    entity_id: &str,
    query: &Query,
    expected: Option<&Token>,
) -> DbResult<Snapshot> {
    snapshot_scoped(db, entity_id, query, expected, None, None)
}

/// Only the displayed album's complete, unfiltered membership can authorize a release editor.
/// A surviving offline catalog entity (or a homonym elsewhere) is not sufficient.
pub fn snapshot_for_album(
    db: &TwilightDb,
    entity_id: &str,
    query: &Query,
    expected: Option<&Token>,
    members: &[String],
    library_revision: i64,
) -> DbResult<Snapshot> {
    snapshot_scoped(
        db,
        entity_id,
        query,
        expected,
        Some((members, library_revision)),
        None,
    )
}

/// Read tags for the selected physical recording while its provider/track membership still exists.
pub fn snapshot_for_recording(
    db: &TwilightDb,
    scope: &crate::music_ratings::RecordingSelection,
    query: &Query,
    expected: Option<&Token>,
) -> DbResult<Snapshot> {
    let id = &scope.detail.as_ref().ok_or_else(|| DbError::invalid_arg("请选择具体录音"))?.entity_id;
    snapshot_scoped(db, id, query, expected, None, Some(scope))
}
fn snapshot_scoped(
    db: &TwilightDb,
    entity_id: &str,
    query: &Query,
    expected: Option<&Token>,
    album: Option<(&[String], i64)>,
    recording: Option<&crate::music_ratings::RecordingSelection>,
) -> DbResult<Snapshot> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let token = token(&tx)?;
        if let Some(scope) = recording {
            scope.verify_member(&tx)?;
        }
        if let Some((members, library)) = album
            && (library != token.content_revision
                || !crate::music_ratings::album_release_targets_conn(&tx, members)?
                    .iter()
                    .any(|r| r.entity_id == entity_id))
        {
            return Err(DbError::AlbumReleaseChanged);
        }
        if let Some(e) = expected {
            fence(e, &token)?;
        }
        let key = entity(&tx, entity_id)?;
        let result = Snapshot {
            token,
            assigned: tags(&tx, Some(&key), query.assigned)?,
            list: query.list.map(|o| tags(&tx, None, o)).transpose()?,
            selected: query
                .selected
                .as_deref()
                .map(|id| detail(&tx, id, query))
                .transpose()?,
            retained: query
                .retained
                .as_ref()
                .map(|id| tag(&tx, id))
                .transpose()
                .or_else(|e| match e {
                    DbError::NotFound(_) => Ok(None),
                    other => Err(other),
                })?,
        };
        tx.commit()?;
        Ok(result)
    })
}
/// Each write checks only its source-defined receipts; a name edit is independent of membership.
pub fn apply(db: &TwilightDb, entity_id: &str, mutation: &Mutation) -> DbResult<Option<Tag>> {
    apply_for_view(db, entity_id, mutation, None)
}
pub fn apply_for_view(
    db: &TwilightDb,
    entity_id: &str,
    mutation: &Mutation,
    observed: Option<Token>,
) -> DbResult<Option<Tag>> {
    apply_scoped(db, entity_id, mutation, observed, None)
}
/// A tag detail can remove another member of that tag; the open recording still fences the operation.
pub fn apply_for_recording(
    db: &TwilightDb,
    scope: &crate::music_ratings::RecordingSelection,
    entity_id: &str,
    mutation: &Mutation,
    observed: Option<Token>,
) -> DbResult<Option<Tag>> {
    apply_scoped(db, entity_id, mutation, observed, Some(scope))
}
fn apply_scoped(
    db: &TwilightDb,
    entity_id: &str,
    mutation: &Mutation,
    observed: Option<Token>,
    recording: Option<&crate::music_ratings::RecordingSelection>,
) -> DbResult<Option<Tag>> {
    db.write(|tx| {
        if let Some(scope) = recording {
            scope.verify_member(tx)?;
        }
        if let Some(t) = observed {
            let actual = token(tx)?;
            same(t.content_revision, actual.content_revision)?;
            same(t.catalog_revision, actual.catalog_revision)?;
        }
        let key = entity(tx, entity_id)?;
        let now = now_epoch_ms();
        let id = match mutation {
            Mutation::Create {
                name,
                tags_revision,
            } => {
                same(*tags_revision, token(tx)?.tags_revision)?;
                let (display, norm) = name_value(name)?;
                unique(tx, &norm, "")?;
                let id = format!("tag:{}", uuid::Uuid::new_v4());
                tx.execute("INSERT INTO personal_tags(id,display_name,normalized_name,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![id,display,norm,now])?;
                id
            }
            Mutation::Rename {
                id,
                name,
                name_revision,
            } => {
                let t = tag(tx, id)?;
                same(*name_revision, t.name_revision)?;
                let (display, norm) = name_value(name)?;
                unique(tx, &norm, id)?;
                if t.name != display {
                    tx.execute("UPDATE personal_tags SET display_name=?,normalized_name=?,updated_at=? WHERE id=?",params![display,norm,now,id])?;
                }
                id.clone()
            }
            Mutation::Delete {
                id,
                name_revision,
                members_revision,
            } => {
                let t = tag(tx, id)?;
                same(*name_revision, t.name_revision)?;
                same(*members_revision, t.members_revision)?;
                tx.execute("DELETE FROM personal_tags WHERE id=?", [id])?;
                return Ok(None);
            }
            Mutation::Member {
                id,
                present,
                members_revision,
            } => {
                let t = tag(tx, id)?;
                same(*members_revision, t.members_revision)?;
                let changed = if *present {
                    tx.execute("INSERT OR IGNORE INTO personal_tag_assignments(tag_id,target_key,created_at,updated_at) VALUES(?1,?2,?3,?3)",params![id,key,now])?
                } else {
                    tx.execute(
                        "DELETE FROM personal_tag_assignments WHERE tag_id=? AND target_key=?",
                        params![id, key],
                    )?
                };
                if changed > 0 {
                    tx.execute(
                        "UPDATE personal_tags SET updated_at=? WHERE id=?",
                        params![now, id],
                    )?;
                    tx.execute("INSERT INTO personal_tag_history(tag_id,target_key,action,changed_at) VALUES(?,?,?,?)",params![id,key,if *present{"add"}else{"remove"},now])?;
                }
                id.clone()
            }
            Mutation::SetColor { id, color } => {
                set_tag_color_tx(tx, id, color.as_deref(), now)?;
                id.clone()
            }
            Mutation::Merge {
                source_id,
                target_id,
            } => {
                merge_tags_tx(tx, source_id, target_id, now)?;
                target_id.clone()
            }
        };
        Ok(Some(tag(tx, &id)?))
    })
}

fn set_tag_color_tx(
    tx: &Transaction<'_>,
    id: &str,
    color: Option<&str>,
    now: i64,
) -> DbResult<Tag> {
    let validated = validate_color(color)?;
    let existing = tag(tx, id)?;
    if existing.color != validated {
        tx.execute(
            "UPDATE personal_tags SET color = ?1, updated_at = ?2 WHERE id = ?3",
            params![validated, now, id],
        )?;
        bump_browse_revision_tx(tx, "tags", now)?;
    }
    tag(tx, id)
}

fn merge_tags_tx(
    tx: &Transaction<'_>,
    source_id: &str,
    target_id: &str,
    now: i64,
) -> DbResult<Tag> {
    if source_id.trim().is_empty() || target_id.trim().is_empty() {
        return Err(DbError::invalid_arg("源标签和目标标签 ID 不能为空"));
    }
    if source_id == target_id {
        return Err(DbError::invalid_arg("不能将标签合并到自身"));
    }
    let _source = tag(tx, source_id)?;
    let _target = tag(tx, target_id)?;

    let keys: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT target_key FROM personal_tag_assignments WHERE tag_id = ?1 ORDER BY target_key ASC",
        )?;
        stmt.query_map([source_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };

    for target_key in &keys {
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO personal_tag_assignments(tag_id, target_key, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?3)",
            params![target_id, target_key, now],
        )?;
        if inserted > 0 {
            tx.execute(
                "INSERT INTO personal_tag_history(tag_id, target_key, action, changed_at)
                 VALUES(?1, ?2, 'add', ?3)",
                params![target_id, target_key, now],
            )?;
        }
        tx.execute(
            "INSERT INTO personal_tag_history(tag_id, target_key, action, changed_at)
             VALUES(?1, ?2, 'remove', ?3)",
            params![source_id, target_key, now],
        )?;
    }

    tx.execute(
        "UPDATE personal_tags SET updated_at = ?1 WHERE id = ?2",
        params![now, target_id],
    )?;
    tx.execute("DELETE FROM personal_tags WHERE id = ?1", [source_id])?;
    tx.execute(
        "DELETE FROM personal_tag_assignments WHERE tag_id = ?1",
        [source_id],
    )?;
    bump_browse_revision_tx(tx, "metadata", now)?;
    tag(tx, target_id)
}

/// Lists all personal tags ordered by normalized name and ID.
pub fn list_all_tags(db: &TwilightDb) -> DbResult<Vec<Tag>> {
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLS} FROM personal_tags t ORDER BY t.normalized_name ASC, t.id ASC"
        ))?;
        let items = stmt
            .query_map([], decode)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(items)
    })
}

/// Creates a personal tag for the local library with optional `#RRGGBB` color.
pub fn create_tag_local(db: &TwilightDb, name: &str, color: Option<&str>) -> DbResult<Tag> {
    let (display, norm) = name_value(name)?;
    let validated_color = validate_color(color)?;
    let now = now_epoch_ms();
    db.write(|tx| {
        unique(tx, &norm, "")?;
        let id = format!("tag:{}", uuid::Uuid::new_v4());
        tx.execute(
            "INSERT INTO personal_tags(id, display_name, normalized_name, color, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?5)",
            params![id, display, norm, validated_color, now],
        )?;
        tag(tx, &id)
    })
}

/// Renames an existing personal tag, optionally checking `expected_name_revision`.
pub fn rename_tag_local(
    db: &TwilightDb,
    id: &str,
    name: &str,
    expected_name_revision: Option<i64>,
) -> DbResult<Tag> {
    let (display, norm) = name_value(name)?;
    let now = now_epoch_ms();
    db.write(|tx| {
        let existing = tag(tx, id)?;
        if let Some(expected) = expected_name_revision {
            same(expected, existing.name_revision)?;
        }
        unique(tx, &norm, id)?;
        if existing.name != display {
            tx.execute(
                "UPDATE personal_tags SET display_name = ?1, normalized_name = ?2, updated_at = ?3 WHERE id = ?4",
                params![display, norm, now, id],
            )?;
        }
        tag(tx, id)
    })
}

/// Updates `personal_tags.color` (validated `#RRGGBB` or `None` to clear) and bumps `tags` revision on change.
pub fn set_tag_color(db: &TwilightDb, id: &str, color: Option<&str>) -> DbResult<Tag> {
    let now = now_epoch_ms();
    db.write(|tx| set_tag_color_tx(tx, id, color, now))
}

/// Deletes a personal tag and cascades its assignments leaving zero orphan rows.
pub fn delete_tag_local(db: &TwilightDb, id: &str) -> DbResult<bool> {
    if id.trim().is_empty() {
        return Ok(false);
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        let deleted = tx.execute("DELETE FROM personal_tags WHERE id = ?1", [id])?;
        tx.execute(
            "DELETE FROM personal_tag_assignments WHERE tag_id = ?1",
            [id],
        )?;
        if deleted > 0 {
            bump_browse_revision_tx(tx, "metadata", now)?;
        }
        Ok(deleted > 0)
    })
}

/// Atomically merges all assignments from `source_id` into `target_id` and deletes `source_id`.
pub fn merge_tags(db: &TwilightDb, source_id: &str, target_id: &str) -> DbResult<Tag> {
    let now = now_epoch_ms();
    db.write(|tx| merge_tags_tx(tx, source_id, target_id, now))
}

/// Bulk assigns or unassigns local library tracks to/from `tag_id`.
///
/// Uses `entity/recording/<recording_id>` when a catalog recording source exists for the track,
/// falling back to `entity/track/<track_id>` for unindexed local tracks.
pub fn assign_tracks_to_tag(
    db: &TwilightDb,
    tag_id: &str,
    track_ids: &[String],
    present: bool,
) -> DbResult<usize> {
    let now = now_epoch_ms();
    db.write(|tx| {
        let _existing = tag(tx, tag_id)?;
        if track_ids.is_empty() {
            return Ok(0);
        }

        let mut target_keys = Vec::new();
        let mut seen_keys = HashSet::new();
        let mut seen_tracks = HashSet::new();

        let mut track_stmt =
            tx.prepare_cached("SELECT source, recording_key FROM tracks WHERE id = ?1")?;
        let mut rec_stmt = tx.prepare_cached(
            "SELECT s.recording_id
             FROM catalog_sources s
             WHERE s.track_id = ?1
               AND s.provider = ?2
               AND s.availability <> 'missing'
               AND s.recording_id <> ''
             LIMIT 1",
        )?;

        for raw_id in track_ids {
            let tid = raw_id.trim();
            if tid.is_empty() || tid.contains('\0') {
                return Err(DbError::invalid_arg("无效的曲目 ID"));
            }
            if !seen_tracks.insert(tid.to_string()) {
                continue;
            }
            let track_info: Option<(String, String)> = track_stmt
                .query_row([tid], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;

            if present {
                let Some((source, _recording_key)) = track_info else {
                    return Err(DbError::NotFound(format!("曲目 {tid} 不存在")));
                };
                let rec_id: Option<String> = rec_stmt
                    .query_row(params![tid, source], |r| r.get(0))
                    .optional()?;
                let key = match rec_id {
                    Some(rec) => build_target_key("entity", "recording", &rec),
                    None => build_target_key("entity", "track", tid),
                };
                if seen_keys.insert(key.clone()) {
                    target_keys.push(key);
                }
            } else {
                let direct_track = build_target_key("entity", "track", tid);
                if seen_keys.insert(direct_track.clone()) {
                    target_keys.push(direct_track);
                }
                if let Some((source, recording_key)) = track_info {
                    if let Some(rec) = rec_stmt
                        .query_row(params![tid, source], |r| r.get::<_, String>(0))
                        .optional()?
                    {
                        let rec_target = build_target_key("entity", "recording", &rec);
                        if seen_keys.insert(rec_target.clone()) {
                            target_keys.push(rec_target);
                        }
                    }
                    if !recording_key.is_empty() {
                        let rec_key_target = build_target_key("entity", "recording", &recording_key);
                        if seen_keys.insert(rec_key_target.clone()) {
                            target_keys.push(rec_key_target);
                        }
                    }
                }
            }
        }
        drop(track_stmt);
        drop(rec_stmt);

        let mut total_changed = 0usize;
        for key in &target_keys {
            let changed = if present {
                tx.execute(
                    "INSERT OR IGNORE INTO personal_tag_assignments(tag_id, target_key, created_at, updated_at)
                     VALUES(?1, ?2, ?3, ?3)",
                    params![tag_id, key, now],
                )?
            } else {
                tx.execute(
                    "DELETE FROM personal_tag_assignments WHERE tag_id = ?1 AND target_key = ?2",
                    params![tag_id, key],
                )?
            };
            if changed > 0 {
                total_changed += changed;
                tx.execute(
                    "INSERT INTO personal_tag_history(tag_id, target_key, action, changed_at)
                     VALUES(?1, ?2, ?3, ?4)",
                    params![tag_id, key, if present { "add" } else { "remove" }, now],
                )?;
            }
        }

        if total_changed > 0 {
            tx.execute(
                "UPDATE personal_tags SET updated_at = ?1 WHERE id = ?2",
                params![now, tag_id],
            )?;
            bump_browse_revision_tx(tx, "metadata", now)?;
        }
        Ok(total_changed)
    })
}

/// Lists local library track IDs matching `tag_id` across direct track assignments,
/// `tracks.recording_key` assignments, and catalog recording/release assignments.
pub fn list_track_ids_for_tag(db: &TwilightDb, tag_id: &str) -> DbResult<Vec<String>> {
    if tag_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT t.id
             FROM tracks t
             JOIN personal_tag_assignments a ON a.tag_id = ?1
             WHERE a.target_key = json_array('entity', 'track', t.id)
                OR (t.recording_key <> '' AND a.target_key = json_array('entity', 'recording', t.recording_key))
                OR EXISTS (
                    SELECT 1
                    FROM catalog_sources s
                    WHERE s.track_id = t.id
                      AND s.provider = t.source
                      AND s.availability <> 'missing'
                      AND (
                          (s.recording_id <> '' AND a.target_key = json_array('entity', 'recording', s.recording_id))
                          OR (s.release_id IS NOT NULL AND s.release_id <> '' AND a.target_key = json_array('entity', 'release', s.release_id))
                      )
                )
             ORDER BY t.rowid_seq ASC",
        )?;
        let ids = stmt
            .query_map([tag_id], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(ids)
    })
}

/// Lists all personal tags assigned to `track_id` (matching direct track or recording assignments).
pub fn list_tags_for_track(db: &TwilightDb, track_id: &str) -> DbResult<Vec<Tag>> {
    if track_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT DISTINCT {COLS}
             FROM personal_tags t
             JOIN personal_tag_assignments a ON a.tag_id = t.id
             LEFT JOIN tracks tr ON tr.id = ?1
             WHERE a.target_key = json_array('entity', 'track', ?1)
                OR (tr.id IS NOT NULL AND tr.recording_key <> '' AND a.target_key = json_array('entity', 'recording', tr.recording_key))
                OR (tr.id IS NOT NULL AND EXISTS (
                    SELECT 1
                    FROM catalog_sources s
                    WHERE s.track_id = tr.id
                      AND s.provider = tr.source
                      AND s.availability <> 'missing'
                      AND s.recording_id <> ''
                      AND a.target_key = json_array('entity', 'recording', s.recording_id)
                ))
             ORDER BY t.normalized_name ASC, t.id ASC"
        ))?;
        let items = stmt
            .query_map([track_id], decode)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(items)
    })
}

/// Batch maps each requested `track_id` to its assigned personal tag IDs (ordered by tag name).
pub fn list_track_tag_ids_map(
    db: &TwilightDb,
    track_ids: &[String],
) -> DbResult<HashMap<String, Vec<String>>> {
    if track_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids_json = serde_json::to_string(track_ids)?;
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT tr.id, t.id, t.normalized_name
             FROM json_each(?1) wanted
             JOIN tracks tr ON tr.id = wanted.value
             JOIN personal_tag_assignments a ON (
                 a.target_key = json_array('entity', 'track', tr.id)
                 OR (tr.recording_key <> '' AND a.target_key = json_array('entity', 'recording', tr.recording_key))
                 OR EXISTS (
                     SELECT 1
                     FROM catalog_sources s
                     WHERE s.track_id = tr.id
                       AND s.provider = tr.source
                       AND s.availability <> 'missing'
                       AND s.recording_id <> ''
                       AND a.target_key = json_array('entity', 'recording', s.recording_id)
                 )
             )
             JOIN personal_tags t ON t.id = a.tag_id
             ORDER BY tr.id ASC, t.normalized_name ASC, t.id ASC",
        )?;
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for row in stmt.query_map([ids_json], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (track_id, tag_id) = row?;
            let entry = map.entry(track_id).or_default();
            if !entry.contains(&tag_id) {
                entry.push(tag_id);
            }
        }
        Ok(map)
    })
}

/// Materialize the ordered queue against ONE revision, separate from public path-free rows.
pub fn playback_plan(
    db: &TwilightDb,
    id: &str,
    expected: &Token,
    source: Option<&str>,
    cancel: &std::sync::atomic::AtomicBool,
) -> DbResult<(Vec<(String, serde_json::Value)>, usize)> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        fence(expected, &token(&tx)?)?;
        tag(&tx, id)?;
        let cte = include_str!("tag_recordings.sql");
        let mut stmt = tx.prepare_cached(&format!(
            "{cte} SELECT id,provider FROM selected ORDER BY dedup_key,id"
        ))?;
        let mut items = Vec::new();
        let mut index = None;
        for row in stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(DbError::invalid_arg("已取消准备标签集合"));
            }
            let (id, provider) = row?;
            if Some(id.as_str()) == source {
                index = Some(items.len());
            }
            let track = crate::catalog::resolve_source_conn(&tx, &id)?
                .ok_or_else(|| DbError::invalid_arg("标签中的来源已变化，请刷新后重试"))?;
            items.push((provider, track));
        }
        drop(stmt);
        tx.commit()?;
        if items.is_empty() {
            return Err(DbError::invalid_arg("此标签当前没有可展开的库内歌曲"));
        }
        if source.is_some() && index.is_none() {
            return Err(DbError::invalid_arg("选中的歌曲已不在标签集合中"));
        }
        Ok((items, index.unwrap_or(0)))
    })
}
pub fn create_queue(
    db: &TwilightDb,
    tag_id: &str,
    expected: &Token,
    items: &[crate::queue::QueueInsertItem],
    index: usize,
    cancel: &std::sync::atomic::AtomicBool,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    db.write(|tx| {
        fence(expected, &token(tx)?)?;
        tag(tx, tag_id)?;
        let check = || {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                Err(DbError::invalid_arg("已取消准备标签集合"))
            } else {
                Ok(())
            }
        };
        check()?;
        let result = crate::queue::create_queue_tx(
            tx,
            None,
            items,
            crate::queue::QueueOrder::Original,
            Some(crate::queue::QueuePlayMode::Sequential),
            Some(index),
            "tag",
            Some(&serde_json::json!({"tagId":tag_id}).to_string()),
        )?;
        check()?;
        Ok(result)
    })
}
