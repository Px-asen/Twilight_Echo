//! Album and recording/track ratings address physical catalog releases or recordings,
//! not a library display group or playback version.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, get_browse_revision_conn},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

#[path = "recording_selection.rs"]
mod recording_selection;
pub use recording_selection::RecordingSelection;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseTarget {
    pub entity_id: String,
    pub title: String,
    pub artist: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingToken {
    pub ratings_revision: i64,
    pub link_revision: i64,
    pub target_key: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingValue {
    pub steps: Option<i64>,
    pub revision: i64,
    pub updated_at: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingDetail {
    pub entity_id: String,
    pub kind: String,
    pub scope: String,
    pub value: Option<RatingValue>,
    pub token: RatingToken,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingHistoryItem {
    pub seq: i64,
    pub steps: Option<i64>,
    /// The v7 GPUI low-level setter did not store a revision in its history rows.
    pub revision: Option<i64>,
    pub updated_at: i64,
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingHistoryPage {
    pub entity_id: String,
    pub kind: String,
    pub scope: String,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<RatingHistoryItem>,
}

/// Exact, unfiltered membership from the local album snapshot; never match on display tags.
pub fn album_release_targets(
    db: &TwilightDb,
    local_member_ids: &[String],
) -> DbResult<Vec<ReleaseTarget>> {
    db.read(|conn| album_release_targets_conn(conn, local_member_ids))
}
pub(crate) fn album_release_targets_conn(
    conn: &Connection,
    local_member_ids: &[String],
) -> DbResult<Vec<ReleaseTarget>> {
    let members = serde_json::to_string(local_member_ids)?;
    let mut st = conn.prepare("SELECT e.id,e.title,e.artist FROM json_each(?1) member
            JOIN catalog_sources s ON s.provider='local' AND s.track_id=member.value
            JOIN catalog_entities e ON e.id=s.release_id AND e.kind='release' AND e.identity='source'
            WHERE s.availability<>'missing' AND EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id)
            AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)
            AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)
            GROUP BY e.id ORDER BY min(member.key),e.id")?;
    let rows = st.query_map([members], |r| {
        Ok(ReleaseTarget {
            entity_id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
pub(crate) fn revisions(conn: &Connection) -> DbResult<(i64, i64)> {
    Ok((
        get_browse_revision_conn(conn, "library")?,
        get_browse_revision_conn(conn, "catalog")?,
    ))
}
pub fn album_revisions(db: &TwilightDb) -> DbResult<(i64, i64)> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let result = revisions(&tx)?;
        tx.commit()?;
        Ok(result)
    })
}
fn detail_conn(conn: &Connection, id: &str) -> DbResult<RatingDetail> {
    detail_conn_kind(conn, id, "release")
}
fn detail_conn_kind(conn: &Connection, id: &str, kind: &str) -> DbResult<RatingDetail> {
    let target = crate::personal_target::resolve(conn, id, kind)?;
    let key = target.key;
    let value = conn
        .query_row(
            "SELECT steps,revision,updated_at FROM personal_rating_values WHERE target_key=?1",
            [&key],
            |r| {
                Ok(RatingValue {
                    steps: r.get(0)?,
                    revision: r.get(1)?,
                    updated_at: r.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(RatingDetail {
        entity_id: id.into(),
        kind: kind.into(),
        scope: target.scope.into(),
        value,
        token: RatingToken {
            ratings_revision: get_browse_revision_conn(conn, "ratings")?,
            link_revision: target.link_revision,
            target_key: key,
        },
    })
}
pub fn detail(db: &TwilightDb, entity_id: &str) -> DbResult<RatingDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let value = detail_conn(&tx, entity_id)?;
        tx.commit()?;
        Ok(value)
    })
}
fn write(
    tx: &Transaction<'_>,
    id: &str,
    token: &RatingToken,
    steps: Option<i64>,
    now: i64,
) -> DbResult<RatingDetail> {
    if steps.is_some_and(|s| !(1..=10).contains(&s)) || now < 0 {
        return Err(DbError::invalid_arg("个人评分必须为 1–10 或清除"));
    }
    let current = detail_conn(tx, id)?;
    check_token(token, &current.token)?;
    store_value(
        tx,
        &current.token.target_key,
        steps,
        if steps.is_some() { "set" } else { "clear" },
        now,
    )?;
    detail_conn(tx, id)
}
pub(crate) fn store_value(
    tx: &Connection,
    key: &str,
    steps: Option<i64>,
    reason: &str,
    now: i64,
) -> DbResult<()> {
    let rev = tx.query_row(
        "INSERT INTO personal_rating_values(target_key,steps,updated_at,revision) VALUES(?1,?2,?3,1)
         ON CONFLICT(target_key) DO UPDATE SET steps=excluded.steps,updated_at=excluded.updated_at,
         revision=personal_rating_values.revision+1 RETURNING revision",
        params![key,steps,now], |row| row.get::<_, i64>(0),
    )?;
    tx.execute(
        "INSERT INTO personal_rating_history(target_key,steps,changed_at,source,revision,reason)
         VALUES(?1,?2,?3,'gpui',?4,?5)",
        params![key, steps, now, rev, reason],
    )?;
    Ok(())
}
fn check_token(token: &RatingToken, current: &RatingToken) -> DbResult<()> {
    check_revision(token.ratings_revision, current.ratings_revision)?;
    check_revision(token.link_revision, current.link_revision)?;
    if token.target_key != current.target_key {
        return Err(DbError::invalid_arg(
            "评分对象已变化，请重新读取评分后再操作",
        ));
    }
    Ok(())
}
pub(crate) fn check_revision(expected: i64, actual: i64) -> DbResult<()> {
    if expected != actual {
        Err(DbError::StaleRevision { expected, actual })
    } else {
        Ok(())
    }
}
pub fn set(
    db: &TwilightDb,
    entity_id: &str,
    token: &RatingToken,
    steps: Option<i64>,
    now: i64,
) -> DbResult<RatingDetail> {
    db.write(|tx| write(tx, entity_id, token, steps, now))
}
pub fn set_for_album(
    db: &TwilightDb,
    entity_id: &str,
    token: &RatingToken,
    steps: Option<i64>,
    now: i64,
    expected_library_revision: i64,
    expected_catalog_revision: i64,
) -> DbResult<RatingDetail> {
    db.write(|tx| {
        let (lib, cat) = revisions(tx)?;
        check_revision(expected_library_revision, lib)?;
        check_revision(expected_catalog_revision, cat)?;
        write(tx, entity_id, token, steps, now)
    })
}
pub fn history(
    db: &TwilightDb,
    entity_id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    read_history(db, entity_id, None, offset, limit)
}
/// The editor shows the history of the same target/revision as its visible rating.
pub fn history_at(
    db: &TwilightDb,
    entity_id: &str,
    token: &RatingToken,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    read_history(db, entity_id, Some(token), offset, limit)
}
fn read_history(
    db: &TwilightDb,
    entity_id: &str,
    token: Option<&RatingToken>,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    read_history_kind(db, entity_id, "release", token, offset, limit)
}
fn read_history_kind(
    db: &TwilightDb,
    entity_id: &str,
    kind: &str,
    token: Option<&RatingToken>,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    if !(1..=100).contains(&limit) || offset > i64::MAX as usize {
        return Err(DbError::invalid_arg("无效的评分历史分页"));
    }
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let detail = detail_conn_kind(&tx, entity_id, kind)?;
        if let Some(token) = token { check_token(token, &detail.token)? }
        let key = &detail.token.target_key;
        let total = tx.query_row(
            "SELECT count(*) FROM personal_rating_history WHERE target_key=?1",
            [key], |r| r.get::<_, usize>(0),
        )?;
        let mut st = tx.prepare("SELECT id,steps,revision,changed_at,reason FROM personal_rating_history WHERE target_key=?1
            ORDER BY (source='electron-v7-backfill'),id DESC LIMIT ?2 OFFSET ?3")?;
        let rows = st.query_map(params![key,limit,offset], |r| {
            Ok(RatingHistoryItem {
                seq: r.get(0)?, steps: r.get(1)?, revision: r.get(2)?,
                updated_at: r.get(3)?, reason: r.get(4)?,
            })
        })?;
        let items = rows.collect::<Result<_, _>>()?;
        drop(st);
        tx.commit()?;
        Ok(RatingHistoryPage {
            entity_id: entity_id.into(), kind: detail.kind, scope: detail.scope, offset, total, items
        })
    })
}

fn resolve_track_recording_id(conn: &Connection, track_id: &str) -> DbResult<String> {
    if track_id.trim().is_empty() || track_id.encode_utf16().count() > 128 || track_id.contains('\0') {
        return Err(DbError::invalid_arg("无效的曲目 ID"));
    }
    let rec_id: Option<String> = conn
        .query_row(
            "SELECT s.recording_id
             FROM catalog_sources s
             JOIN tracks t ON t.id = ?1
             WHERE s.track_id = t.id
               AND s.provider = t.source
               AND s.availability <> 'missing'
               AND s.recording_id <> ''
             LIMIT 1",
            params![track_id],
            |r| r.get(0),
        )
        .optional()?;
    rec_id.ok_or_else(|| DbError::invalid_arg("歌曲尚未完成目录索引，请稍后再试"))
}

pub(crate) fn sync_recording_track_rating_mirror_tx(
    tx: &Transaction<'_>,
    target_key: &str,
    steps: Option<i64>,
    now: i64,
) -> DbResult<()> {
    let parsed: Vec<String> = serde_json::from_str(target_key).unwrap_or_default();
    let changed = match parsed.as_slice() {
        [scope, kind, id] if scope == "entity" && kind == "track" => tx.execute(
            "UPDATE tracks SET rating_steps = ?1 WHERE id = ?2",
            params![steps, id],
        )?,
        [scope, kind, id] if scope == "entity" && kind == "recording" => tx.execute(
            "UPDATE tracks
             SET rating_steps = ?1
             WHERE id IN (
                 SELECT s.track_id FROM catalog_sources s
                 WHERE s.recording_id = ?2
                   AND s.provider = tracks.source
                   AND s.availability <> 'missing'
             )
             OR recording_key = ?2
             OR logical_track_key = ?2",
            params![steps, id],
        )?,
        [scope, kind, target_id] if scope == "identity" && kind == "recording" => tx.execute(
            "UPDATE tracks
             SET rating_steps = ?1
             WHERE id IN (
                 SELECT s.track_id
                 FROM metadata_identity_links l
                 JOIN catalog_sources s ON s.recording_id = l.entity_id
                 WHERE l.target_id = ?2
                   AND l.kind = 'recording'
                   AND l.state = 'confirmed'
                   AND s.provider = tracks.source
                   AND s.availability <> 'missing'
             )",
            params![steps, target_id],
        )?,
        _ => 0,
    };
    if changed > 0 {
        bump_browse_revision_tx(tx, "library", now)?;
    }
    Ok(())
}

fn detail_local_track_conn(conn: &Connection, track_id: &str) -> DbResult<RatingDetail> {
    if track_id.trim().is_empty() || track_id.encode_utf16().count() > 128 || track_id.contains('\0') {
        return Err(DbError::invalid_arg("无效的曲目 ID"));
    }
    if let Ok(recording_id) = resolve_track_recording_id(conn, track_id) {
        return detail_conn_kind(conn, &recording_id, "recording");
    }
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
        [track_id],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(DbError::NotFound(format!("曲目 {track_id} 不存在")));
    }
    let key = crate::personal::build_target_key("entity", "track", track_id);
    let value = conn
        .query_row(
            "SELECT steps, revision, updated_at FROM personal_rating_values WHERE target_key = ?1",
            [&key],
            |r| {
                Ok(RatingValue {
                    steps: r.get(0)?,
                    revision: r.get(1)?,
                    updated_at: r.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(RatingDetail {
        entity_id: track_id.into(),
        kind: "track".into(),
        scope: "entity".into(),
        value,
        token: RatingToken {
            ratings_revision: get_browse_revision_conn(conn, "ratings")?,
            link_revision: 0,
            target_key: key,
        },
    })
}

pub fn recording_detail(db: &TwilightDb, recording_id: &str) -> DbResult<RatingDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let value = detail_conn_kind(&tx, recording_id, "recording")?;
        tx.commit()?;
        Ok(value)
    })
}

pub fn set_recording(
    db: &TwilightDb,
    recording_id: &str,
    token: &RatingToken,
    steps: Option<i64>,
    now: i64,
) -> DbResult<RatingDetail> {
    if steps.is_some_and(|s| !(1..=10).contains(&s)) || now < 0 {
        return Err(DbError::invalid_arg("个人评分必须为 1–10 或清除"));
    }
    db.write(|tx| {
        let current = detail_conn_kind(tx, recording_id, "recording")?;
        check_token(token, &current.token)?;
        store_value(
            tx,
            &current.token.target_key,
            steps,
            if steps.is_some() { "set" } else { "clear" },
            now,
        )?;
        sync_recording_track_rating_mirror_tx(tx, &current.token.target_key, steps, now)?;
        detail_conn_kind(tx, recording_id, "recording")
    })
}

pub fn track_detail(db: &TwilightDb, track_id: &str) -> DbResult<RatingDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let recording_id = resolve_track_recording_id(&tx, track_id)?;
        let value = detail_conn_kind(&tx, &recording_id, "recording")?;
        tx.commit()?;
        Ok(value)
    })
}

/// Reads rating detail for a local track, using its catalog recording when indexed or falling
/// back to the direct `entity/track/<track_id>` target key for unindexed tracks.
pub fn local_track_detail(db: &TwilightDb, track_id: &str) -> DbResult<RatingDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let value = detail_local_track_conn(&tx, track_id)?;
        tx.commit()?;
        Ok(value)
    })
}

pub fn set_track_rating(
    db: &TwilightDb,
    track_id: &str,
    expected_token: Option<&RatingToken>,
    steps: Option<i64>,
    now: i64,
) -> DbResult<RatingDetail> {
    if steps.is_some_and(|s| !(1..=10).contains(&s)) || now < 0 {
        return Err(DbError::invalid_arg("个人评分必须为 1–10 或清除"));
    }
    db.write(|tx| {
        let current = detail_local_track_conn(tx, track_id)?;
        if let Some(token) = expected_token {
            check_token(token, &current.token)?;
        }
        store_value(
            tx,
            &current.token.target_key,
            steps,
            if steps.is_some() { "set" } else { "clear" },
            now,
        )?;
        sync_recording_track_rating_mirror_tx(tx, &current.token.target_key, steps, now)?;
        detail_local_track_conn(tx, track_id)
    })
}

/// Alias for [`set_track_rating`] supporting both catalog-indexed and unindexed local tracks.
pub fn set_local_track_rating(
    db: &TwilightDb,
    track_id: &str,
    expected_token: Option<&RatingToken>,
    steps: Option<i64>,
    now: i64,
) -> DbResult<RatingDetail> {
    set_track_rating(db, track_id, expected_token, steps, now)
}

pub fn recording_history(
    db: &TwilightDb,
    recording_id: &str,
    token: Option<&RatingToken>,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    read_history_kind(db, recording_id, "recording", token, offset, limit)
}

pub fn track_history(
    db: &TwilightDb,
    track_id: &str,
    token: Option<&RatingToken>,
    offset: usize,
    limit: usize,
) -> DbResult<RatingHistoryPage> {
    let recording_id = db.read(|conn| resolve_track_recording_id(conn, track_id))?;
    read_history_kind(db, &recording_id, "recording", token, offset, limit)
}

/// Browse item for the Personal Ratings panel across tracks, recordings, and releases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalRatedItem {
    pub target_key: String,
    pub entity_id: String,
    pub track_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub steps: i64,
    pub updated_at: i64,
    pub revision: i64,
}

pub(crate) struct TargetDisplayMeta {
    pub entity_id: String,
    pub track_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
}

pub(crate) fn resolve_target_display(
    conn: &Connection,
    target_key: &str,
) -> DbResult<TargetDisplayMeta> {
    let parsed: Vec<String> = serde_json::from_str(target_key).unwrap_or_default();
    let (scope, kind, id) = match parsed.as_slice() {
        [s, k, i] => (s.as_str(), k.as_str(), i.as_str()),
        _ => {
            return Ok(TargetDisplayMeta {
                entity_id: target_key.to_string(),
                track_id: None,
                kind: "unknown".to_string(),
                title: target_key.to_string(),
                artist: String::new(),
                album: String::new(),
                cover_url: None,
            });
        }
    };

    type TrackMetaRow = (String, String, String, String, Option<String>);
    let pick = |primary: String, fallback: String| {
        if primary.trim().is_empty() {
            fallback
        } else {
            primary
        }
    };

    match (scope, kind) {
        ("entity", "track") => {
            let track: Option<TrackMetaRow> = conn
                .query_row(
                    "SELECT id, title, artist, album, cover_ref FROM tracks WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            if let Some((tid, title, artist, album, cover_url)) = track {
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: Some(tid),
                    kind: kind.to_string(),
                    title: pick(title, id.to_string()),
                    artist,
                    album,
                    cover_url,
                })
            } else {
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: None,
                    kind: kind.to_string(),
                    title: id.to_string(),
                    artist: String::new(),
                    album: String::new(),
                    cover_url: None,
                })
            }
        }
        ("entity", "recording") => {
            let track: Option<TrackMetaRow> = conn
                .query_row(
                    "SELECT t.id, t.title, t.artist, t.album, t.cover_ref
                     FROM catalog_sources s
                     JOIN tracks t ON t.id = s.track_id AND t.source = s.provider
                     WHERE s.recording_id = ?1 AND s.availability <> 'missing'
                     ORDER BY t.rowid_seq ASC
                     LIMIT 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?
                .or_else(|| {
                    conn.query_row(
                        "SELECT id, title, artist, album, cover_ref
                         FROM tracks
                         WHERE recording_key = ?1 OR logical_track_key = ?1
                         ORDER BY rowid_seq ASC
                         LIMIT 1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()
                    .ok()
                    .flatten()
                });
            let entity: Option<(String, String)> = conn
                .query_row(
                    "SELECT title, artist FROM catalog_entities WHERE id = ?1 AND kind = 'recording'",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (e_title, e_artist) = entity.unwrap_or_default();
            if let Some((tid, title, artist, album, cover_url)) = track {
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: Some(tid),
                    kind: kind.to_string(),
                    title: pick(title, pick(e_title, id.to_string())),
                    artist: pick(artist, e_artist),
                    album,
                    cover_url,
                })
            } else {
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: None,
                    kind: kind.to_string(),
                    title: pick(e_title, id.to_string()),
                    artist: e_artist,
                    album: String::new(),
                    cover_url: None,
                })
            }
        }
        ("identity", "recording") => {
            let track: Option<TrackMetaRow> = conn
                .query_row(
                    "SELECT t.id, t.title, t.artist, t.album, t.cover_ref
                     FROM metadata_identity_links l
                     JOIN catalog_sources s ON s.recording_id = l.entity_id
                     JOIN tracks t ON t.id = s.track_id AND t.source = s.provider
                     WHERE l.target_id = ?1
                       AND l.kind = 'recording'
                       AND l.state = 'confirmed'
                       AND s.availability <> 'missing'
                     ORDER BY t.rowid_seq ASC
                     LIMIT 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let fallback_name: Option<String> = conn
                .query_row(
                    "SELECT name FROM identity_targets WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some((tid, title, artist, album, cover_url)) = track {
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: Some(tid),
                    kind: kind.to_string(),
                    title: pick(title, fallback_name.unwrap_or_else(|| id.to_string())),
                    artist,
                    album,
                    cover_url,
                })
            } else {
                let entity: Option<(String, String)> = conn
                    .query_row(
                        "SELECT e.title, e.artist
                         FROM metadata_identity_links l
                         JOIN catalog_entities e ON e.id = l.entity_id
                         WHERE l.target_id = ?1 AND l.kind = 'recording' AND l.state = 'confirmed'
                         LIMIT 1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let (e_title, e_artist) = entity.unwrap_or_default();
                Ok(TargetDisplayMeta {
                    entity_id: id.to_string(),
                    track_id: None,
                    kind: kind.to_string(),
                    title: pick(e_title, fallback_name.unwrap_or_else(|| id.to_string())),
                    artist: e_artist,
                    album: String::new(),
                    cover_url: None,
                })
            }
        }
        ("entity", "release") => {
            let entity: Option<(String, String)> = conn
                .query_row(
                    "SELECT title, artist FROM catalog_entities WHERE id = ?1 AND kind = 'release'",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let track_info: Option<(String, String, Option<String>)> = conn
                .query_row(
                    "SELECT t.album, t.artist, t.cover_ref
                     FROM catalog_sources s
                     JOIN tracks t ON t.id = s.track_id AND t.source = s.provider
                     WHERE s.release_id = ?1 AND s.availability <> 'missing'
                     ORDER BY t.rowid_seq ASC
                     LIMIT 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let (e_title, e_artist) = entity.unwrap_or_default();
            let (t_album, t_artist, cover_url) = track_info.unwrap_or_default();
            let title = pick(e_title, pick(t_album.clone(), id.to_string()));
            let album = pick(t_album, title.clone());
            Ok(TargetDisplayMeta {
                entity_id: id.to_string(),
                track_id: None,
                kind: kind.to_string(),
                title,
                artist: pick(e_artist, t_artist),
                album,
                cover_url,
            })
        }
        ("identity", "release") => {
            let entity: Option<(String, String, Option<String>)> = conn
                .query_row(
                    "SELECT e.title, e.artist,
                            (SELECT t.cover_ref FROM catalog_sources s
                             JOIN tracks t ON t.id = s.track_id AND t.source = s.provider
                             WHERE s.release_id = e.id AND s.availability <> 'missing'
                             ORDER BY t.rowid_seq ASC LIMIT 1)
                     FROM metadata_identity_links l
                     JOIN catalog_entities e ON e.id = l.entity_id
                     WHERE l.target_id = ?1 AND l.kind = 'release' AND l.state = 'confirmed'
                     LIMIT 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let fallback_name: Option<String> = conn
                .query_row(
                    "SELECT name FROM identity_targets WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            let (e_title, e_artist, cover_url) = entity.unwrap_or_default();
            let title = pick(e_title, fallback_name.unwrap_or_else(|| id.to_string()));
            Ok(TargetDisplayMeta {
                entity_id: id.to_string(),
                track_id: None,
                kind: kind.to_string(),
                title: title.clone(),
                artist: e_artist,
                album: title,
                cover_url,
            })
        }
        ("identity", _) => {
            let entity: Option<(String, String)> = conn
                .query_row(
                    "SELECT e.title, e.artist
                     FROM metadata_identity_links l
                     JOIN catalog_entities e ON e.id = l.entity_id
                     WHERE l.target_id = ?1 AND l.kind = ?2 AND l.state = 'confirmed'
                     LIMIT 1",
                    params![id, kind],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let fallback_name: Option<String> = conn
                .query_row(
                    "SELECT name FROM identity_targets WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            let (e_title, e_artist) = entity.unwrap_or_default();
            Ok(TargetDisplayMeta {
                entity_id: id.to_string(),
                track_id: None,
                kind: kind.to_string(),
                title: pick(e_title, fallback_name.unwrap_or_else(|| id.to_string())),
                artist: e_artist,
                album: String::new(),
                cover_url: None,
            })
        }
        _ => {
            let entity: Option<(String, String)> = conn
                .query_row(
                    "SELECT title, artist FROM catalog_entities WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (e_title, e_artist) = entity.unwrap_or_default();
            Ok(TargetDisplayMeta {
                entity_id: id.to_string(),
                track_id: None,
                kind: kind.to_string(),
                title: pick(e_title, id.to_string()),
                artist: e_artist,
                album: String::new(),
                cover_url: None,
            })
        }
    }
}

pub(crate) fn matches_kind_filter(wanted: &str, actual: &str) -> bool {
    let actual = actual.to_ascii_lowercase();
    if matches!(wanted, "recording" | "track") {
        matches!(actual.as_str(), "recording" | "track")
    } else {
        actual == wanted
    }
}

/// Lists rated personal items (excluding cleared `NULL` tombstones), supporting minimum half-star
/// step filtering, kind filtering, sorting (`rating_desc`, `rating_asc`, `updated_desc`), and paging.
pub fn list_rated_items(
    db: &TwilightDb,
    min_steps: Option<i64>,
    kind_filter: Option<&str>,
    sort: &str,
    offset: usize,
    limit: usize,
) -> DbResult<(usize, Vec<PersonalRatedItem>)> {
    let kf = kind_filter
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all");
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT target_key, steps, updated_at, revision
             FROM personal_rating_values
             WHERE steps IS NOT NULL
               AND (?1 IS NULL OR steps >= ?1)",
        )?;
        let raw_rows: Vec<(String, i64, i64, i64)> = stmt
            .query_map([min_steps], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut items = Vec::with_capacity(raw_rows.len());
        for (target_key, steps, updated_at, revision) in raw_rows {
            let meta = resolve_target_display(conn, &target_key)?;
            if let Some(ref wanted) = kf
                && !matches_kind_filter(wanted, &meta.kind)
            {
                continue;
            }
            items.push(PersonalRatedItem {
                target_key,
                entity_id: meta.entity_id,
                track_id: meta.track_id,
                kind: meta.kind,
                title: meta.title,
                artist: meta.artist,
                album: meta.album,
                cover_url: meta.cover_url,
                steps,
                updated_at,
                revision,
            });
        }

        match sort.trim().to_ascii_lowercase().as_str() {
            "rating_asc" => items.sort_by(|a, b| {
                a.steps
                    .cmp(&b.steps)
                    .then_with(|| b.updated_at.cmp(&a.updated_at))
                    .then_with(|| a.target_key.cmp(&b.target_key))
            }),
            "updated_desc" => items.sort_by(|a, b| {
                b.updated_at
                    .cmp(&a.updated_at)
                    .then_with(|| b.steps.cmp(&a.steps))
                    .then_with(|| a.target_key.cmp(&b.target_key))
            }),
            _ => items.sort_by(|a, b| {
                b.steps
                    .cmp(&a.steps)
                    .then_with(|| b.updated_at.cmp(&a.updated_at))
                    .then_with(|| a.target_key.cmp(&b.target_key))
            }),
        }

        let total = items.len();
        if limit == 0 || offset >= total {
            return Ok((total, Vec::new()));
        }
        let end = offset.saturating_add(limit).min(total);
        Ok((total, items[offset..end].to_vec()))
    })
}
