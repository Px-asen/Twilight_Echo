//! A source entity owns its personal data until it acquires a confirmed identity of the same kind.
use crate::{DbError, DbResult, personal::build_target_key};
use rusqlite::{Connection, OptionalExtension, params};

pub(crate) struct Target {
    pub key: String,
    pub scope: &'static str,
    pub link_revision: i64,
}
pub(crate) fn resolve(db: &Connection, entity: &str, kind: &str) -> DbResult<Target> {
    if entity.trim().is_empty() || entity.encode_utf16().count() > 128 || entity.contains('\0') {
        return Err(DbError::invalid_arg("无效的音乐实体"));
    }
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM catalog_entities WHERE id=?1 AND kind=?2 AND identity='source')",params![entity,kind],|r|r.get::<_,bool>(0))? {
        return Err(DbError::invalid_arg(if kind=="release" {"请选择已索引的具体专辑发行版"} else {"请选择已索引的具体来源实体"}))
    }
    // Works organize a collection only; they never inherit a playback identity.
    if kind == "work" {
        return Ok(Target { key: build_target_key("entity", kind, entity), scope: "entity", link_revision: 0 });
    }
    let link:Option<(i64,String,Option<String>)>=db.query_row("SELECT revision,state,target_id FROM metadata_identity_links WHERE entity_id=?1 AND kind=?2",params![entity,kind],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let link_revision = link.as_ref().map_or(0, |l| l.0);
    if let Some((_, state, Some(target))) = link
        && state == "confirmed"
        && !target.is_empty()
    {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM identity_targets WHERE id=?1 AND kind=?2)",
            params![target, kind],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(DbError::invalid_arg("身份类型不匹配，请重新核对关联"));
        }
        return Ok(Target {
            key: build_target_key("identity", kind, &target),
            scope: "identity",
            link_revision,
        });
    }
    if kind == "artist" {
        let mut st=db.prepare("SELECT DISTINCT ir.target_id FROM music_exploration_refs er
            JOIN metadata_identity_refs ir ON ir.provider=er.provider AND ir.kind=er.kind AND ir.id_type=er.id_type AND ir.value=er.value
            JOIN identity_targets t ON t.id=ir.target_id AND t.kind='artist'
            JOIN metadata_identity_links l ON l.target_id=t.id AND l.kind='artist' AND l.state='confirmed'
            WHERE er.entity_id=?1 AND er.kind='artist' LIMIT 2")?;
        let rows = st
            .query_map([entity], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        match rows.as_slice() {
            [id] => {
                return Ok(Target {
                    key: build_target_key("identity", kind, id),
                    scope: "identity",
                    link_revision: 0,
                });
            }
            [] => (),
            _ => {
                return Err(DbError::invalid_arg(
                    "人物的明确外部引用指向不同身份，请先复核关联",
                ));
            }
        }
    }
    Ok(Target {
        key: build_target_key("entity", kind, entity),
        scope: "entity",
        link_revision,
    })
}
