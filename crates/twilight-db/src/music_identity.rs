//! Native reads of retained external identities and review candidates.
use crate::{DbError, DbResult, TwilightDb, catalog::CatalogKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
mod input;
mod upgrade;
pub(crate) use upgrade::reconcile_schema12;
pub mod apple;
pub mod apple_artist;
mod explicit;
pub mod fanart_artist;
pub use explicit::{IdentityReport, IdentityScope};
pub mod isrc;
pub mod ncm_artist;
mod script_fold;
pub(crate) mod impact;
pub mod review;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalReference {
    pub provider: String,
    pub kind: CatalogKind,
    pub id_type: String,
    pub value: String,
}
impl ExternalReference {
    pub fn public_url(&self) -> Option<String> {
        let k = self.kind.as_str();
        let id = &self.value;
        let numeric =
            !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit());
        if self.id_type == "native" && numeric {
            if self.provider == "ncm" && id.len() <= 16 {
                let k = match k {
                    "release" => "album",
                    "recording" => "song",
                    "artist" => "artist",
                    _ => return None,
                };
                return Some(format!("https://music.163.com/#/{k}?id={id}"));
            }
            if self.provider == apple::PROVIDER && id.len() <= 16 {
                // Store IDs are shared by every storefront, but a link needs one; a URL
                // without it lands on the store's home page instead of the item.
                let k = match k {
                    "release" | "album_project" => "album",
                    "recording" => "song",
                    _ => "artist",
                };
                return Some(format!("https://music.apple.com/cn/{k}/_/{id}"));
            }
            if id.len() <= 12 {
                match (self.provider.as_str(), k) {
                    ("vocadb", "artist" | "album_project") => {
                        return Some(format!(
                            "https://vocadb.net/{}/{id}",
                            if k == "artist" { "Ar" } else { "Al" }
                        ));
                    }
                    ("theaudiodb", "artist" | "album_project") => {
                        return Some(format!(
                            "https://www.theaudiodb.com/{}/{id}",
                            if k == "artist" { "artist" } else { "album" }
                        ));
                    }
                    ("discogs", "artist" | "release" | "album_project") => {
                        return Some(format!(
                            "https://www.discogs.com/{}/{id}",
                            if k == "album_project" { "master" } else { k }
                        ));
                    }
                    _ => {}
                }
            }
        }
        (self.provider == "musicbrainz"
            && self.id_type == "mbid"
            && id.len() == 36
            && uuid::Uuid::parse_str(id).is_ok())
        .then(|| {
            format!(
                "https://musicbrainz.org/{}/{id}",
                if k == "album_project" {
                    "release-group"
                } else {
                    k
                }
            )
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirmation {
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityLink {
    pub id: String,
    pub entity_id: String,
    pub kind: CatalogKind,
    pub revision: i64,
    pub target_id: Option<String>,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<Confirmation>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityDetail {
    pub entity_id: String,
    pub kind: CatalogKind,
    pub link: Option<IdentityLink>,
    pub references: Vec<ExternalReference>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidatePage {
    pub total: usize,
    pub items: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityHistoryItem {
    pub seq: i64,
    pub state: String,
    pub changed_at: i64,
    pub target_id: Option<String>,
    pub name: String,
    pub references: Vec<ExternalReference>,
    pub has_snapshot: bool,
    pub restored_from: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentityHistoryPage {
    pub input_version: String,
    pub link_revision: i64,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<IdentityHistoryItem>,
}

pub fn history(
    db: &TwilightDb,
    id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<IdentityHistoryPage> {
    if !(1..=100).contains(&limit) || offset > i64::MAX as usize {
        return Err(DbError::invalid_arg("身份历史分页无效"));
    }
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;let current=detail_conn(&tx,id)?;
        let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=?1 AND s.availability<>'missing' AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id) AND (s.provider<>'local' OR (EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id))))",[id],|r|r.get(0))?;
        if !active{return Err(DbError::invalid_arg("此条目已不在可用音乐库中"));}
        let link=current.link.as_ref().map_or("",|l|l.id.as_str());
        let total=tx.query_row("SELECT COUNT(*) FROM metadata_identity_history WHERE link_id=?1",[link],|r|r.get::<_,i64>(0))? as usize;
        let mut stmt=tx.prepare("SELECT seq,state,changed_at,target_id,evidence FROM metadata_identity_history WHERE link_id=?1 ORDER BY seq DESC LIMIT ?2 OFFSET ?3")?;
        let mut rows=stmt.query(params![link,limit as i64,offset as i64])?;let mut items=Vec::new();
        while let Some(row)=rows.next()?{
            let seq:i64=row.get(0)?;let state:String=row.get(1)?;let target:Option<String>=row.get(3)?;
            let evidence=if matches!(state.as_str(),"detached"|"replaced") {
                tx.query_row("SELECT evidence FROM metadata_identity_history WHERE link_id=?1 AND target_id=?2 AND state='confirmed' AND seq<=?3 ORDER BY seq DESC LIMIT 1",params![link,target,seq],|r|r.get::<_,String>(0)).optional()?
            }else{Some(row.get::<_,String>(4)?)};
            let audit:Option<Value>=evidence.as_deref().map(serde_json::from_str).transpose()?;
            let references=audit.as_ref().and_then(review::audit_refs);
            let valid=references.is_some();
            items.push(IdentityHistoryItem{seq,state:state.clone(),changed_at:row.get(2)?,target_id:target,name:if valid{audit.as_ref().unwrap()["name"].as_str().unwrap().into()}else{String::new()},references:if valid{references.unwrap_or_default()}else{Vec::new()},has_snapshot:state=="confirmed"&&valid,restored_from:if state=="confirmed"{audit.as_ref().and_then(|v|v["decision"]["restoredFrom"].as_i64())}else{None}});
        }
        drop(rows);drop(stmt);let input_version=input::version(&tx,id)?;let link_revision=current.link.as_ref().map_or(0,|l|l.revision);tx.commit()?;Ok(IdentityHistoryPage{offset,total,items,input_version,link_revision})
    })
}

/// Same revision-fenced detach transaction as the source: preserve the target and receipts,
/// suppress its candidates, update the artist compatibility link, and mark related jobs dirty.
pub fn detach(
    db: &TwilightDb,
    link_id: &str,
    expected_revision: i64,
    now: i64,
) -> DbResult<IdentityDetail> {
    detach_inner(db, link_id, expected_revision, None, now)
}
pub fn detach_reviewed(
    db: &TwilightDb,
    link_id: &str,
    expected_revision: i64,
    personal_stamp: (i64, i64),
    now: i64,
) -> DbResult<IdentityDetail> {
    detach_inner(db, link_id, expected_revision, Some(personal_stamp), now)
}
fn detach_inner(
    db: &TwilightDb,
    link_id: &str,
    expected_revision: i64,
    personal: Option<(i64, i64)>,
    now: i64,
) -> DbResult<IdentityDetail> {
    db.write(|tx|{
        if let Some(receipt)=personal && review::stamp(tx)?!=receipt{return Err(DbError::invalid_arg("评分或偏好已变化，请重新核对身份"));}
        let entity:Option<String>=tx.query_row("SELECT entity_id FROM metadata_identity_links WHERE id=?1",[link_id],|r|r.get(0)).optional()?;
        let entity=entity.ok_or_else(||DbError::NotFound("关联不存在".into()))?;
        let current=detail_conn(tx,&entity)?;let link=current.link.as_ref().unwrap();
        if link.revision!=expected_revision{return Err(DbError::StaleRevision{expected:expected_revision,actual:link.revision});}
        if link.state!="confirmed"{return Err(DbError::invalid_arg("当前没有已确认关联"));}
        for reference in &current.references {
            tx.execute("INSERT OR REPLACE INTO metadata_identity_suppressions VALUES(?1,?2,?3,?4,?5,'detached',?6)",params![entity,reference.kind.as_str(),reference.provider,reference.id_type,reference.value,now])?;
        }
        tx.execute("UPDATE metadata_identity_candidates SET state='rejected',revision=revision+1,payload=json_set(payload,'$.state','rejected','$.suppressed',json('true'),'$.revision',revision+1,'$.updatedAt',?1) WHERE entity_id=?2 AND EXISTS(SELECT 1 FROM json_each(payload,'$.references') r JOIN metadata_identity_suppressions s ON s.entity_id=metadata_identity_candidates.entity_id AND s.kind=json_extract(r.value,'$.kind') AND s.provider=json_extract(r.value,'$.provider') AND s.id_type=json_extract(r.value,'$.idType') AND s.value=json_extract(r.value,'$.value'))",params![now as f64,entity])?;
        tx.execute("UPDATE metadata_identity_links SET state='detached',revision=revision+1 WHERE id=?1",[link_id])?;
        if link.kind==CatalogKind::Artist {
            let mbid=current.references.iter().find(|r|r.provider=="musicbrainz"&&r.id_type=="mbid").map_or("",|r|r.value.as_str());
            tx.execute("INSERT OR IGNORE INTO metadata_subjects(id) VALUES(?1)",[&entity])?;
            tx.execute("UPDATE metadata_subjects SET target_id=?1,mbid=?2,state='detached',revision=revision+1 WHERE id=?3",params![link.target_id,mbid,entity])?;
            tx.execute("INSERT INTO metadata_link_history(entity_id,target_id,mbid,state,evidence,changed_at) VALUES(?1,?2,?3,'detached','{}',?4)",params![entity,link.target_id,mbid,now])?;
        }
        tx.execute("INSERT INTO metadata_identity_history(link_id,state,target_id,evidence,changed_at) VALUES(?1,'detached',?2,'{}',?3)",params![link.id,link.target_id,now])?;
        tx.execute("INSERT INTO metadata_identification_schedule(entity_id,origin) SELECT id,'history' FROM catalog_entities WHERE id=?1 OR id IN (SELECT entity_id FROM metadata_identity_links WHERE target_id=?2 AND state='confirmed') ON CONFLICT(entity_id) DO UPDATE SET dirty=1",params![entity,link.target_id])?;
        crate::library::bump_browse_revision_tx(tx,"metadata",now)?;
        detail_conn(tx,&entity)
    })
}

fn entity_kind(conn: &Connection, id: &str) -> DbResult<CatalogKind> {
    let kind: Option<String> = conn
        .query_row("SELECT kind FROM catalog_entities WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    CatalogKind::parse(
        &kind.ok_or_else(|| DbError::NotFound("音乐实体不存在，请先完成目录索引".into()))?,
    )
}
pub(crate) fn detail_conn(conn: &Connection, id: &str) -> DbResult<IdentityDetail> {
    let kind = entity_kind(conn, id)?;
    let row:Option<(String,String,i64,Option<String>,String)>=conn.query_row("SELECT id,kind,revision,target_id,state FROM metadata_identity_links WHERE entity_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    let mut references = Vec::new();
    let link = if let Some((link_id, link_kind, revision, target, state)) = row {
        let confirmation = if state == "confirmed" {
            let raw:Option<String>=conn.query_row("SELECT evidence FROM metadata_identity_history WHERE link_id=?1 AND state='confirmed' ORDER BY seq DESC LIMIT 1",[&link_id],|r|r.get(0)).optional()?;
            let history: Option<Value> = raw.as_deref().map(serde_json::from_str).transpose()?;
            let automatic = history
                .as_ref()
                .is_some_and(|v| v["decision"]["mode"] == "automatic");
            Some(Confirmation {
                mode: if automatic {
                    "automatic"
                } else if history.is_some() {
                    "manual"
                } else {
                    "legacy"
                }
                .into(),
                rule: if automatic {
                    history
                        .as_ref()
                        .and_then(|v| v["decision"]["rule"].as_str())
                        .map(str::to_owned)
                } else {
                    None
                },
            })
        } else {
            None
        };
        if state == "confirmed"
            && let Some(target) = &target
        {
            let mut stmt=conn.prepare("SELECT provider,kind,id_type,value FROM metadata_identity_refs WHERE target_id=?1 ORDER BY provider,kind,id_type,value")?;
            let mut rows = stmt.query([target])?;
            while let Some(row) = rows.next()? {
                references.push(ExternalReference {
                    provider: row.get(0)?,
                    kind: CatalogKind::parse(&row.get::<_, String>(1)?)?,
                    id_type: row.get(2)?,
                    value: row.get(3)?,
                });
            }
        }
        Some(IdentityLink {
            id: link_id,
            entity_id: id.into(),
            kind: CatalogKind::parse(&link_kind)?,
            revision,
            target_id: target,
            state,
            confirmation,
        })
    } else {
        None
    };
    Ok(IdentityDetail {
        entity_id: id.into(),
        kind,
        link,
        references,
    })
}
pub fn detail(db: &TwilightDb, id: &str) -> DbResult<IdentityDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let detail = detail_conn(&tx, id)?;
        tx.commit()?;
        Ok(detail)
    })
}
pub fn candidates(
    db: &TwilightDb,
    id: &str,
    state: Option<&str>,
    offset: usize,
    limit: usize,
) -> DbResult<CandidatePage> {
    if !(1..=100).contains(&limit)
        || offset > i64::MAX as usize
        || state.is_some_and(|s| !matches!(s, "candidate" | "confirmed" | "rejected"))
    {
        return Err(DbError::invalid_arg("候选分页条件无效"));
    }
    let page = || db.read(|conn|{
        let tx=conn.unchecked_transaction()?;entity_kind(&tx,id)?;
        let total=tx.query_row("SELECT COUNT(*) FROM metadata_identity_candidates WHERE entity_id=?1 AND (?2 IS NULL OR state=?2)",params![id,state],|r|r.get::<_,i64>(0))? as usize;
        let mut stmt=tx.prepare("SELECT payload FROM metadata_identity_candidates WHERE entity_id=?1 AND (?2 IS NULL OR state=?2) ORDER BY id LIMIT ?3 OFFSET ?4")?;
        let raw=stmt.query_map(params![id,state,limit as i64,offset as i64],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
        let items=raw.iter().map(|v|serde_json::from_str(v)).collect::<Result<Vec<_>,_>>()?;
        drop(stmt);tx.commit()?;Ok(CandidatePage{total,items})
    });
    let initial = page()?;
    if refresh_candidate_names(db, id, &initial.items)? { page() } else { Ok(initial) }
}

/// Keep the common path a WAL read. Old CJK receipts go to the same first-party matcher
/// and SQLite writer as fresh ones, once, bounded by the requested page.
fn refresh_candidate_names(db: &TwilightDb, entity: &str, items: &[Value]) -> DbResult<bool> {
    let ids: Vec<&str> = items.iter().filter(|v| {
        matches!(v["provider"].as_str(), Some("ncm" | "musicbrainz"))
            && v["evidence"]["nameComparison"].is_null()
            && v["evidence"]["conflicts"].is_array() && v["evidence"]["matches"].is_array()
            && ["name","summary"].iter().any(|key| v[key].as_str().is_some_and(|s|
                s.chars().any(|c| matches!(c as u32, 0x3400..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3347f))))
    }).filter_map(|v| v["id"].as_str()).collect();
    if ids.is_empty() { return Ok(false); }
    let result = crate::metadata_work::execute(db, crate::metadata_work::Command::RefreshCandidateNames,
        serde_json::json!([entity, ids]))?;
    Ok(result == true)
}
