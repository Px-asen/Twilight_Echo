//! Transactional identity review for an explicitly selected catalog entry.
use super::impact::Domain;
pub use super::impact::{Impact, Related};
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Candidate { id: String, revision: i64 },
    History { seq: i64, input_version: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub entity: String,
    pub link_revision: i64,
    pub origin: Origin,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub request: Request,
    pub current: IdentityDetail,
    pub evidence: Value,
    pub proposed: Option<String>,
    pub references: Vec<ExternalReference>,
    pub stale: bool,
    pub conflicts: Vec<String>,
    pub action: String,
    pub attach: bool,
    pub rating: Option<Impact>,
    pub preference: Option<Impact>,
}
impl Preview {
    pub fn can_confirm(&self) -> bool {
        !self.stale
            && self.conflicts.is_empty()
            && (!matches!(self.request.origin, Origin::History { .. }) || self.action != "keep")
    }
    pub fn can_reject(&self) -> bool {
        matches!(self.request.origin, Origin::Candidate { .. })
            && !self.stale
            && self.evidence["state"] != "rejected"
            && !(self.evidence["state"] == "confirmed" && self.action == "keep")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Confirm,
    Reject,
    Attach,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    pub rating: Option<String>,
    pub preference: Option<String>,
}
fn changed() -> DbError {
    DbError::invalid_arg("识别依据、个人资料或关联已变化，请重新读取后复核")
}
fn valid_key(s: &str, n: usize) -> bool {
    !s.is_empty()
        && s.len() <= n
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn valid_ref(r: &ExternalReference) -> bool {
    valid_key(&r.provider, 128)
        && valid_key(&r.id_type, 64)
        && !r.value.is_empty()
        && !r.value.contains('\0')
        && r.value.encode_utf16().count() <= 512
        && (!r.provider.eq_ignore_ascii_case("musicbrainz")
            || (r.id_type.eq_ignore_ascii_case("mbid")
                && r.value.len() == 36
                && uuid::Uuid::parse_str(&r.value).is_ok()))
}
pub(super) fn refs(c: &Connection, target: Option<&str>) -> DbResult<Vec<ExternalReference>> {
    let mut st=c.prepare_cached("SELECT provider,kind,id_type,value FROM metadata_identity_refs WHERE target_id=? ORDER BY provider,kind,id_type,value")?;
    let mut rows = st.query([target])?;
    let mut refs = vec![];
    while let Some(r) = rows.next()? {
        refs.push(ExternalReference {
            provider: r.get(0)?,
            kind: CatalogKind::parse(&r.get::<_, String>(1)?)?,
            id_type: r.get(2)?,
            value: r.get(3)?,
        })
    }
    Ok(refs)
}
pub(super) fn audit_refs(v: &Value) -> Option<Vec<ExternalReference>> {
    if !v["inputVersion"].is_string() || !v["name"].is_string() || !v["evidence"].is_object() {
        return None;
    }
    let rows = v["references"].as_array()?;
    if !(1..=16).contains(&rows.len())
        || rows
            .iter()
            .any(|r| r.as_object().is_none_or(|o| o.len() != 4))
    {
        return None;
    }
    let refs: Vec<ExternalReference> = serde_json::from_value(v["references"].clone()).ok()?;
    refs.iter().all(valid_ref).then_some(refs)
}
fn read(c: &Connection, req: &Request) -> DbResult<Preview> {
    let current = detail_conn(c, &req.entity)?;
    let link = current.link.as_ref();
    let rev = link.map_or(0, |l| l.revision);
    let prior = link
        .filter(|l| l.state == "confirmed")
        .and_then(|l| l.target_id.as_deref());
    let stamp = input::version(c, &req.entity)?;
    let historical = matches!(req.origin, Origin::History { .. });
    let mut stale = req.link_revision != rev || !input::active(c, &req.entity, historical)?;
    let mut conflicts = vec![];
    let mut attach = false;
    let (evidence, target, references) = match &req.origin {
        Origin::Candidate { id, revision } => {
            let raw:String=c.query_row("SELECT payload FROM metadata_identity_candidates WHERE id=? AND entity_id=? AND revision=? AND kind=? AND state=json_extract(payload,'$.state')",params![id,req.entity,revision,current.kind.as_str()],|r|r.get(0)).optional()?.ok_or_else(changed)?;
            let a: Value = serde_json::from_str(&raw)?;
            let list =
                audit_refs(&a).ok_or_else(|| DbError::invalid_arg("候选快照无效，请重新识别"))?;
            if a["id"] != id.as_str()
                || a["entityId"] != req.entity
                || a["kind"] != current.kind.as_str()
                || a["revision"] != *revision
                || list.iter().any(|r| r.kind != current.kind)
            {
                return Err(changed());
            }
            stale |= a["inputVersion"] != stamp
                || a["linkRevision"] != rev
                || !input::member_current(c, &a)?;
            let mut targets = BTreeSet::new();
            for r in &list {
                if let Some(id)=c.query_row("SELECT target_id FROM metadata_identity_refs WHERE provider=? AND kind=? AND id_type=? AND value=?",params![r.provider,r.kind.as_str(),r.id_type,r.value],|r|r.get::<_,String>(0)).optional()?{targets.insert(id);}
            }
            if targets.len() > 1 {
                conflicts.push("external_references_belong_to_different_targets".into())
            }
            let target = targets.first().cloned();
            let target_refs = if targets.len() == 1 {
                refs(c, target.as_deref())?
            } else {
                vec![]
            };
            if list.len() == 1
                && matches!(current.kind, CatalogKind::Release | CatalogKind::Artist)
                && a["provider"] == "ncm"
                && prior.is_some()
                && (target.is_none() || target.as_deref() == prior)
            {
                let r = &list[0];
                attach = r.provider == "ncm"
                    && r.id_type == "native"
                    && r.value.len() <= 16
                    && !r.value.starts_with('0')
                    && r.value.bytes().all(|x| x.is_ascii_digit())
                    && !current
                        .references
                        .iter()
                        .any(|r| r.provider == "ncm" && r.id_type == "native")
            }
            let mut all = list.clone();
            all.extend(target_refs);
            namespace_conflicts(&all, &mut conflicts);
            (a, target, list)
        }
        Origin::History { seq, input_version } => {
            let (state,target,raw):(String,Option<String>,String)=c.query_row("SELECT h.state,h.target_id,h.evidence FROM metadata_identity_history h JOIN metadata_identity_links l ON l.id=h.link_id WHERE l.entity_id=? AND h.seq=?",params![req.entity,seq],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or_else(changed)?;
            let a: Value = serde_json::from_str(&raw)?;
            let list = audit_refs(&a);
            let live = refs(c, target.as_deref())?;
            stale |= stamp != *input_version
                || a["inputVersion"] != stamp
                || !input::member_current(c, &a)?;
            if state != "confirmed"
                || list.is_none()
                || a["entityId"] != req.entity
                || a["kind"] != current.kind.as_str()
            {
                conflicts.push("history_confirmation_snapshot_unavailable".into())
            }
            if target.is_none()
                || live.is_empty()
                || live.iter().any(|r| r.kind != current.kind || !valid_ref(r))
            {
                conflicts.push("history_target_unavailable".into())
            }
            if list.iter().flatten().any(|r| !live.contains(r)) {
                conflicts.push("history_references_changed".into())
            }
            namespace_conflicts(&live, &mut conflicts);
            (a, target, live)
        }
    };
    let action = if prior.is_none() {
        "link"
    } else if prior == target.as_deref() {
        "keep"
    } else {
        "replace"
    }
    .into();
    if let Some(t) = &target
        && !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM identity_targets WHERE id=? AND kind=?)",
            params![t, current.kind.as_str()],
            |r| r.get::<_, bool>(0),
        )?
    {
        if !conflicts.iter().any(|v| v == "history_target_unavailable") {
            conflicts.push("history_target_unavailable".into())
        }
    }
    let rating = Domain::Rating.impact(c, &req.entity, current.kind, target.as_deref(), &[])?;
    let preference = Domain::Preference.impact(
        c,
        &req.entity,
        current.kind,
        target.as_deref(),
        if historical { &[] } else { &references },
    )?;
    Ok(Preview {
        request: req.clone(),
        current,
        evidence,
        proposed: target,
        references,
        stale,
        attach: attach && !stale && conflicts.is_empty(),
        conflicts,
        action,
        rating,
        preference,
    })
}
fn namespace_conflicts(refs: &[ExternalReference], conflicts: &mut Vec<String>) {
    let mut known = BTreeMap::new();
    for r in refs {
        if known
            .insert((&r.provider, r.kind.as_str(), &r.id_type), &r.value)
            .is_some_and(|v| v != &r.value)
        {
            conflicts.push("conflicting_ids_in_same_namespace".into());
            break;
        }
    }
}
pub fn preview(db: &TwilightDb, req: &Request) -> DbResult<Preview> {
    let preview = db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let out = read(&tx, req)?;
        tx.commit()?;
        Ok(out)
    })?;
    // Direct archive/deep links can bypass the candidate list. Require a fresh review if
    // its retained spelling evidence changed rather than accepting an obsolete revision.
    if matches!(req.origin, Origin::Candidate { .. }) &&
        super::refresh_candidate_names(db, &req.entity, std::slice::from_ref(&preview.evidence))? {
        return Err(changed());
    }
    Ok(preview)
}

fn suppress(
    c: &Connection,
    id: &str,
    refs: &[ExternalReference],
    reason: &str,
    now: i64,
) -> DbResult<()> {
    for r in refs {
        c.execute(
            "INSERT OR REPLACE INTO metadata_identity_suppressions VALUES(?,?,?,?,?,?,?)",
            params![
                id,
                r.kind.as_str(),
                r.provider,
                r.id_type,
                r.value,
                reason,
                now
            ],
        )?;
    }
    Ok(())
}
fn mark_suppressed(c: &Connection, id: &str, now: i64) -> DbResult<()> {
    c.execute("UPDATE metadata_identity_candidates SET state='rejected',revision=revision+1,payload=json_set(payload,'$.state','rejected','$.suppressed',json('true'),'$.revision',revision+1,'$.updatedAt',?1) WHERE entity_id=?2 AND EXISTS(SELECT 1 FROM json_each(payload,'$.references') r JOIN metadata_identity_suppressions s ON s.entity_id=metadata_identity_candidates.entity_id AND s.kind=json_extract(r.value,'$.kind') AND s.provider=json_extract(r.value,'$.provider') AND s.id_type=json_extract(r.value,'$.idType') AND s.value=json_extract(r.value,'$.value'))",params![now,id])?;
    Ok(())
}
pub(super) fn settle(c: &Connection, id: &str, candidate: Option<&str>, yes: bool, now: i64) -> DbResult<()> {
    if let Some(cid) = candidate {
        c.execute("UPDATE metadata_jobs SET state='completed',payload=json_set(payload,'$.state','completed','$.outcome','matched','$.reason',?1,'$.updatedAt',?2) WHERE entity_id=?3 AND state='needs_review' AND json_extract(payload,'$.type')='resolve' AND json_type(payload,'$.candidate')='object' AND json_extract(payload,'$.candidateId')=?4",params![if yes{"confirmed"}else{"rejected"},now,id,cid])?;
    }
    c.execute("UPDATE metadata_jobs SET state='completed',payload=json_set(payload,'$.state','completed','$.reason',?1,'$.updatedAt',?2) WHERE entity_id=?3 AND state='needs_review' AND json_extract(payload,'$.type')='identify' AND json_type(payload,'$.identification')='object' AND (?4 OR NOT EXISTS(SELECT 1 FROM json_each(metadata_jobs.payload,'$.identification.candidateIds') j JOIN metadata_identity_candidates c ON c.id=j.value WHERE c.state='candidate'))",params![if yes{"identity_confirmed"}else{"candidates_reviewed"},now,id,yes])?;
    Ok(())
}
pub fn decide(
    db: &TwilightDb,
    receipt: &Preview,
    d: Decision,
    choices: &Choices,
    now: i64,
) -> DbResult<IdentityDetail> {
    db.write(|tx| apply(tx, receipt, d, choices, now))
}
fn apply(
    tx: &Transaction<'_>,
    receipt: &Preview,
    d: Decision,
    choice: &Choices,
    now: i64,
) -> DbResult<IdentityDetail> {
    let p = read(tx, &receipt.request)?;
    if &p != receipt || p.stale {
        return Err(changed());
    }
    let yes = d != Decision::Reject;
    let attach = d == Decision::Attach;
    if (yes && !p.can_confirm()) || (!yes && !p.can_reject()) || (attach && !p.attach) {
        return Err(DbError::invalid_arg("无法执行此身份决定，请重新核对引用"));
    }
    let id = &p.request.entity;
    let kind = p.current.kind;
    let historical = matches!(p.request.origin, Origin::History { .. });
    let previous = p
        .current
        .link
        .as_ref()
        .filter(|l| l.state == "confirmed")
        .and_then(|l| l.target_id.as_deref());
    let link = p
        .current
        .link
        .as_ref()
        .map(|l| l.id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    tx.execute(
        "INSERT OR IGNORE INTO metadata_identity_links VALUES(?,?,?,0,NULL,'unresolved')",
        params![link, id, kind.as_str()],
    )?;
    let target = if attach {
        previous.map(str::to_owned)
    } else {
        p.proposed.clone()
    }
    .or_else(|| yes.then(|| uuid::Uuid::new_v4().to_string()));
    let cid = p.evidence["id"].as_str();
    let mut audit = p.evidence.clone();
    let mut decision = json!({"mode":"manual"});
    if let Origin::History { seq, .. } = p.request.origin {
        decision["restoredFrom"] = json!(seq)
    }
    if attach {
        decision["attachToCurrent"] = json!(true);
        let mut refs = p.current.references.clone();
        refs.extend(p.references.clone());
        audit["references"] = json!(refs);
    }
    if historical {
        audit["references"] = json!(p.references)
    }
    if yes {
        let t = target.as_deref().ok_or_else(changed)?;
        if !attach {
            for (domain, impact, choice, key) in [
                (
                    Domain::Rating,
                    p.rating.as_ref(),
                    choice.rating.as_deref(),
                    "ratingResolution",
                ),
                (
                    Domain::Preference,
                    p.preference.as_ref(),
                    choice.preference.as_deref(),
                    "preferenceResolution",
                ),
            ] {
                domain.apply(tx, kind, t, impact, choice, now)?;
                if let (Some(ch), Some(i)) = (choice, impact) {
                    decision[key] = json!({"revision":i.revision,"choice":ch});
                }
            }
        } else if choice != &Choices::default() {
            return Err(changed());
        }
        if let Some(old) = previous.filter(|old| *old != t) {
            suppress(tx, id, &p.current.references, "replaced", now)?;
            mark_suppressed(tx, id, now)?;
            tx.execute("INSERT INTO metadata_identity_history(link_id,candidate_id,state,target_id,evidence,changed_at) VALUES(?,?,'replaced',?,?,?)",params![link,if historical{None}else{cid},old,if historical{"{}".into()}else{p.evidence.to_string()},now])?;
        }
        if !historical {
            tx.execute(
                "INSERT OR IGNORE INTO identity_targets VALUES(?1,'internal',?2,?1,?3)",
                params![t, kind.as_str(), p.evidence["name"].as_str()],
            )?;
        }
        for r in &p.references {
            if !historical {
                tx.execute(
                    "INSERT OR IGNORE INTO metadata_identity_refs VALUES(?,?,?,?,?)",
                    params![r.provider, kind.as_str(), r.id_type, r.value, t],
                )?;
            }
            tx.execute("DELETE FROM metadata_identity_suppressions WHERE entity_id=? AND kind=? AND provider=? AND id_type=? AND value=?",params![id,kind.as_str(),r.provider,r.id_type,r.value])?;
        }
        tx.execute("UPDATE metadata_identity_links SET target_id=?,state='confirmed',revision=revision+1 WHERE id=?",params![t,link])?;
        audit["decision"] = decision;
        if kind == CatalogKind::Artist {
            let all = refs(tx, Some(t))?;
            let mb = all
                .iter()
                .find(|r| r.provider == "musicbrainz" && r.id_type == "mbid")
                .map_or("", |r| &r.value);
            tx.execute(
                "INSERT OR IGNORE INTO metadata_subjects(id) VALUES(?)",
                [id],
            )?;
            tx.execute("UPDATE metadata_subjects SET target_id=?,mbid=?,state='confirmed',revision=revision+1 WHERE id=?",params![t,mb,id])?;
            tx.execute("INSERT INTO metadata_link_history(entity_id,target_id,mbid,state,evidence,changed_at) VALUES(?,?,?,'confirmed',?,?)",params![id,t,mb,audit.to_string(),now])?;
        }
    } else {
        if choice != &Choices::default() {
            return Err(changed());
        }
        suppress(tx, id, &p.references, "rejected", now)?;
        audit["decision"] = decision;
    }
    let state = if yes { "confirmed" } else { "rejected" };
    if !historical {
        let mut saved = p.evidence.clone();
        let rev = saved["revision"].as_i64().ok_or_else(changed)? + 1;
        saved["state"] = json!(state);
        saved["suppressed"] = json!(!yes);
        saved["revision"] = json!(rev);
        saved["updatedAt"] = json!(now);
        tx.execute(
            "UPDATE metadata_identity_candidates SET state=?,revision=?,payload=? WHERE id=?",
            params![state, rev, saved.to_string(), cid],
        )?;
    }
    settle(tx, id, if historical { None } else { cid }, yes, now)?;
    tx.execute("INSERT INTO metadata_identity_history(link_id,candidate_id,state,target_id,evidence,changed_at) VALUES(?,?,?,?,?,?)",params![link,cid,state,target,audit.to_string(),now])?;
    tx.execute("INSERT INTO metadata_identification_schedule(entity_id,origin) SELECT id,'history' FROM catalog_entities WHERE id=?1 OR id IN (SELECT entity_id FROM metadata_identity_links WHERE target_id=?2 AND state='confirmed') ON CONFLICT(entity_id) DO UPDATE SET dirty=1",params![id,target])?;
    crate::library::bump_browse_revision_tx(tx, "metadata", now)?;
    detail_conn(tx, id)
}

pub fn personal_stamp(db: &TwilightDb) -> DbResult<(i64, i64)> {
    db.read(stamp)
}
pub(super) fn stamp(c: &Connection) -> DbResult<(i64, i64)> {
    Ok(c.query_row("SELECT (SELECT revision FROM browse_revisions WHERE scope='ratings'),(SELECT revision FROM browse_revisions WHERE scope='preferences')",[],|r|Ok((r.get(0)?,r.get(1)?)))?)
}
