//! Three-way import. A tag deleted or renamed natively stays that way on the next launch;
//! independent changes on opposite sides survive. The baseline moves with the successful transaction.
use super::*;
use crate::DbError;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SourceTag {
    name: String,
    norm: String,
    name_rev: i64,
    members_rev: i64,
    at: i64,
    members: BTreeSet<String>,
}
fn conflict(id: &str) -> DbError {
    DbError::Sync(format!(
        "标签 {id} 在原版和 GPUI 中都有修改；请核对两份资料后重试。"
    ))
}
fn keys(c: &Connection, id: &str) -> DbResult<BTreeSet<String>> {
    let mut st =
        c.prepare_cached("SELECT target_key FROM personal_tag_assignments WHERE tag_id=?")?;
    Ok(st
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}
pub(super) fn sync_legacy_tags(
    legacy: &Connection, original_path:&Path,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "personal_tags")? {
        return Ok(());
    }
    let origin = fs::canonicalize(original_path)?
    .to_string_lossy()
    .replace('\\', "/");
    #[cfg(windows)]
    let origin = origin.to_lowercase();
    let mut incoming = BTreeMap::<String, SourceTag>::new();
    let has_column = |table: &str, column: &str| {
        legacy.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            params![table, column],
            |r| r.get::<_, bool>(0),
        )
    };
    let nr = if has_column("personal_tags", "name_revision")? {
        "name_revision"
    } else {
        "1"
    };
    let mr = if has_column("personal_tags", "members_revision")? {
        "members_revision"
    } else {
        "0"
    };
    let mut st=legacy.prepare(&format!("SELECT id,name,normalized_name,{nr},{mr},updated_at FROM personal_tags WHERE profile_id='default'"))?;
    for row in st.query_map([], |r| {
        Ok((
            r.get(0)?,
            SourceTag {
                name: r.get(1)?,
                norm: r.get(2)?,
                name_rev: r.get(3)?,
                members_rev: r.get(4)?,
                at: r.get(5)?,
                members: Default::default(),
            },
        ))
    })? {
        let (id, mut tag) = row?;
        if tag.norm.is_empty() {
            tag.norm = crate::music_tags::name_value(&tag.name)?.1;
        }
        incoming.insert(id, tag);
    }
    if table_exists(legacy, "personal_tag_members")?
        && legacy.query_row(
            "SELECT EXISTS(SELECT 1 FROM personal_tag_members WHERE profile_id='default')",
            [],
            |r| r.get::<_, bool>(0),
        )?
    {
        let identity = if has_column("catalog_entities", "identity")? {
            "e.identity"
        } else {
            "'source'"
        };
        let mut st=legacy.prepare(&format!("SELECT m.tag_id,m.entity_id,e.kind,{identity} FROM personal_tag_members m LEFT JOIN catalog_entities e ON e.id=m.entity_id WHERE m.profile_id='default'"))?;
        for row in st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })? {
            let (tag, id, kind, identity) = row?;
            let kind = kind
                .filter(|k| {
                    matches!(k.as_str(), "recording" | "release" | "artist" | "work")
                        && identity.as_deref() == Some("source")
                })
                .ok_or_else(|| DbError::Sync(format!("标签成员 {id} 不是具体目录实体")))?;
            incoming
                .get_mut(&tag)
                .ok_or_else(|| DbError::Sync(format!("标签 {tag} 不存在")))?
                .members
                .insert(build_target_key("entity", &kind, &id));
        }
    }
    let (source_rev, link_rev) = if table_exists(legacy, "personal_tags_state")? {
        legacy
            .query_row(
                "SELECT revision,link_revision FROM personal_tags_state WHERE profile_id='default'",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?
            .unwrap_or_default()
    } else {
        (0, 0)
    };
    let count = incoming
        .values()
        .map(|v| 1 + v.members.len())
        .sum::<usize>();
    let changed = db.write(|tx| {
        let wm = read_watermark(tx, "legacy_tags")?;
        let old_untyped = wm.watermark_ms > 0 && wm.watermark_text.is_empty();
        let mut before = BTreeMap::<String, SourceTag>::new();
        let mut st = tx.prepare("SELECT id,snapshot FROM tag_import_baselines WHERE origin=?")?;
        for row in st.query_map([&origin], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
            let (id, json) = row?;
            before.insert(id, serde_json::from_str(&json)?);
        }
        drop(st);
        let old_revision = crate::library::get_browse_revision_conn(tx, "tags")?;
        let mut changed = 0;
        for (id, previous) in &before {
            if incoming.contains_key(id) {
                continue;
            }
            let local: Option<String> = tx
                .query_row(
                    "SELECT display_name FROM personal_tags WHERE id=?",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(name) = local {
                if name != previous.name || keys(tx, id)? != previous.members {
                    return Err(conflict(id));
                }
                tx.execute("DELETE FROM personal_tags WHERE id=?", [id])?;
            }
            tx.execute(
                "DELETE FROM tag_import_baselines WHERE origin=? AND id=?",
                params![origin, id],
            )?;
            changed += 1;
        }
        for (id, source) in &incoming {
            let prev = before.get(id);
            if !old_untyped && prev == Some(source) {
                continue;
            }
            let local: Option<(String, i64)> = tx
                .query_row(
                    "SELECT display_name,updated_at FROM personal_tags WHERE id=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((name, at)) = local {
                if name != source.name && prev.is_none_or(|p| p.name != source.name) {
                    if prev.is_some_and(|p| p.name != name) || (prev.is_none() && at > source.at) {
                        return Err(conflict(id));
                    }
                    tx.execute("UPDATE personal_tags SET normalized_name=?,display_name=?,updated_at=max(updated_at,?) WHERE id=?",params![source.norm,source.name,source.at,id])?;
                }
            } else if prev.is_some() {
                return Err(conflict(id));
            } else {
                tx.execute("INSERT INTO personal_tags(id,display_name,normalized_name,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![id,source.name,source.norm,source.at])?;
            }
            for key in &source.members {
                if old_untyped {
                    let t: Vec<String> = serde_json::from_str(key)?;
                    if t[1] != "recording" {
                        let wrong = build_target_key("entity", "recording", &t[2]);
                        tx.execute("UPDATE personal_tag_history SET target_key=?3 WHERE tag_id=?1 AND target_key=?2",params![id,wrong,key])?;
                        tx.execute("INSERT OR IGNORE INTO personal_tag_assignments(tag_id,target_key,created_at,updated_at) SELECT tag_id,?3,created_at,updated_at FROM personal_tag_assignments WHERE tag_id=?1 AND target_key=?2",params![id,wrong,key])?;
                        tx.execute(
                            "DELETE FROM personal_tag_assignments WHERE tag_id=?1 AND target_key=?2",
                            params![id, wrong],
                        )?;
                    }
                }
                if !old_untyped && prev.is_some_and(|p| p.members.contains(key)) {
                    continue;
                }
                let removed=(old_untyped||prev.is_none()) && tx.query_row("SELECT action='remove' FROM personal_tag_history WHERE tag_id=? AND target_key=? ORDER BY changed_at DESC,id DESC LIMIT 1",params![id,key],|r|r.get::<_,bool>(0)).optional()?.unwrap_or(false);
                if removed {
                    tx.execute(
                        "DELETE FROM personal_tag_assignments WHERE tag_id=? AND target_key=?",
                        params![id, key],
                    )?;
                } else {
                    tx.execute("INSERT OR IGNORE INTO personal_tag_assignments(tag_id,target_key,created_at,updated_at) VALUES(?1,?2,?3,?3)",params![id,key,source.at])?;
                }
            }
            if let Some(prev) = prev {
                for key in prev.members.difference(&source.members) {
                    tx.execute(
                        "DELETE FROM personal_tag_assignments WHERE tag_id=? AND target_key=?",
                        params![id, key],
                    )?;
                }
            }
            tx.execute("UPDATE personal_tags SET members_revision=max(members_revision,?),name_revision=max(name_revision,?),updated_at=max(updated_at,?) WHERE id=?",params![source.members_rev,source.name_rev,source.at,id])?;
            tx.execute("INSERT INTO tag_import_baselines(origin,id,snapshot) VALUES(?,?,?) ON CONFLICT(origin,id) DO UPDATE SET snapshot=excluded.snapshot",params![origin,id,serde_json::to_string(source)?])?;
            changed += 1 + source.members.len();
        }
        let tags_rev = if changed > 0 {
            source_rev.max(old_revision + 1)
        } else {
            source_rev
        };
        for (scope, rev) in [("tags", tags_rev), ("tagLinks", link_rev)] {
            tx.execute(
                "UPDATE browse_revisions SET revision=max(revision,?) WHERE scope=?",
                params![rev, scope],
            )?;
        }
        if changed > 0 || wm.watermark_text != "receipts-v2" {
            write_watermark(
                tx,
                "legacy_tags",
                &WatermarkRecord {
                    watermark_revision: source_rev + link_rev,
                    watermark_ms: count as i64,
                    watermark_text: "receipts-v2".into(),
                    source_mtime_ms: 0,
                    source_size: 0,
                },
                now,
            )?;
        }
        Ok(changed)
    })?;
    report.tags_synced += changed;
    Ok(())
}
