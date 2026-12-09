//! Source-key playback guards for the exact, filtered member row (not a title or provider track ID).
use super::*;
use crate::{catalog, library, playlist_migration::source_key, queue, version_store};
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub provider: String,
    key: String,
}
#[derive(Clone, Debug)]
pub struct Plan {
    pub scope: Value,
    pub anchor: String,
    pub version_id: Option<String>,
    pub candidates: Vec<Candidate>,
    rules: version_store::Snapshot,
}
fn stale() -> DbError {
    DbError::GenreBrowseChanged
}
fn token(c: &Connection, scope: &Value) -> DbResult<()> {
    let t = &scope["token"];
    for (k, field) in [
        ("genres", "genresRevision"),
        ("catalog", "catalogRevision"),
        ("library", "contentRevision"),
        ("metadata", "metadataRevision"),
    ] {
        if t[field].as_i64() != Some(get_browse_revision_conn(c, k)?) {
            return Err(stale());
        }
    }
    if t["expiresAt"]
        .as_i64()
        .is_some_and(|e| e <= library::now_epoch_ms())
    {
        return Err(stale());
    }
    Ok(())
}
impl Reader {
    pub fn allowed(
        &self,
        scope: &Value,
        ids: &[String],
        ctx: &BTreeMap<String, String>,
        sep: &str,
    ) -> DbResult<Vec<String>> {
        let mut v = vec![];
        for batch in ids.chunks(200) {
            let r = self.read(
                "contains",
                json!({"scope":scope,"ids":batch}),
                ctx.clone(),
                sep,
            )?;
            v.extend(serde_json::from_value::<Vec<String>>(r)?)
        }
        Ok(v)
    }
    pub fn plan(
        &self,
        db: &TwilightDb,
        scope: &Value,
        id: &str,
        unified: bool,
        order: &[String],
        ctx: &BTreeMap<String, String>,
        sep: &str,
    ) -> DbResult<Plan> {
        if self.allowed(scope, &[id.into()], ctx, sep)?.is_empty() {
            return Err(stale());
        }
        let mut seen = std::collections::BTreeSet::new();
        if order.len() > 128
            || order.iter().any(|k| {
                k.is_empty()
                    || k.len() > 128
                    || !k.bytes().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || b"._:-".contains(&c)
                    })
                    || !seen.insert(k)
            })
        {
            return Err(DbError::invalid_arg("来源顺序无效"));
        }
        let mut plan=db.read(|c|{let tx=c.unchecked_transaction()?;token(&tx,scope)?;
    let key:String=tx.query_row("SELECT source_key FROM catalog_sources WHERE id=?",[id],|r|r.get(0))?;
    let rules=version_store::read_conn(&tx,db)?;let d=&rules.graph.tracks;
    let current=unified.then(||d.versions.iter().find(|v|v.sources.contains(&key))).flatten();
    let family=current.and_then(|v|d.families.iter().find(|f|f.versions.contains(&v.id)));
    let selected=family.and_then(|f|f.preferred_version.as_ref()).and_then(|id|d.versions.iter().find(|v|&v.id==id)).or(current);
    let keys=selected.map_or_else(||vec![key],|s|s.sources.clone());let preferred=selected.and_then(|v|v.preferred_source.as_ref());let version_id=selected.map(|v|v.id.clone());
    let mut rows={let mut st=tx.prepare("SELECT s.id,s.provider,s.source_key,CASE WHEN a.value GLOB '[0-9]*' THEN CAST(a.value AS INTEGER) END FROM catalog_sources s LEFT JOIN catalog_state a ON a.key='membership_added:'||s.id WHERE s.source_key IN (SELECT value FROM json_each(?1)) AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)")?;
     st.query_map([serde_json::to_string(&keys)?],|r|Ok((Candidate{id:r.get(0)?,provider:r.get(1)?,key:r.get(2)?},r.get::<_,Option<i64>>(3)?)))?.collect::<Result<Vec<_>,_>>()?};
    let priority=|k:&str|order.iter().position(|p|p==k).unwrap_or(order.len());
    rows.sort_by(|(a,at),(b,bt)|(Some(&b.key)==preferred).cmp(&(Some(&a.key)==preferred)).then_with(||priority(&a.provider).cmp(&priority(&b.provider))).then_with(||at.unwrap_or(i64::MAX).cmp(&bt.unwrap_or(i64::MAX))).then_with(||a.id.encode_utf16().cmp(b.id.encode_utf16())));
    tx.commit()?;Ok(Plan{scope:scope.clone(),anchor:id.into(),version_id,rules,candidates:rows.into_iter().map(|r|r.0).collect()})})?;
        let mut allowed = self.allowed(
            scope,
            &plan
                .candidates
                .iter()
                .map(|s| s.id.clone())
                .collect::<Vec<_>>(),
            ctx,
            sep,
        )?;
        allowed.sort();
        plan.candidates
            .retain(|c| allowed.binary_search(&c.id).is_ok() && (unified || c.id == id));
        Ok(plan)
    }
}
fn track(c: &Connection, p: &Plan, i: usize) -> DbResult<Option<Value>> {
    token(c, &p.scope)?;
    version_store::fence(c, &p.rules).map_err(|e| {
        if matches!(e, DbError::InvalidArgument(_)) {
            stale()
        } else {
            e
        }
    })?;
    let cand = p.candidates.get(i).ok_or_else(stale)?;
    if !c.query_row("SELECT EXISTS(SELECT 1 FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id WHERE s.id=? AND s.source_key=? AND s.provider=?)",params![cand.id,cand.key,cand.provider],|r|r.get::<_,bool>(0))?{return Err(stale())}
    let t = catalog::resolve_source_conn(c, &cand.id)?;
    if let Some(t) = &t
        && source_key(t)? != cand.key
    {
        return Err(stale());
    }
    Ok(t)
}
impl Plan {
    pub fn track(&self, db: &TwilightDb, i: usize) -> DbResult<Option<Value>> {
        db.read(|c| {
            let tx = c.unchecked_transaction()?;
            let r = track(&tx, self, i)?;
            tx.commit()?;
            Ok(r)
        })
    }
    pub fn queue(
        &self,
        db: &TwilightDb,
        i: usize,
        item: &queue::QueueInsertItem,
        cancel: &AtomicBool,
    ) -> DbResult<queue::LibraryQueueSnapshot> {
        db.write(|tx|{
    if cancel.load(Ordering::Acquire){return Err(stale())}let value=track(tx,self,i)?.ok_or_else(stale)?;let cand=&self.candidates[i];
    // Local playback resolves the library track at adoption, streaming requires a bound snapshot.
    let valid = match &item.snapshot_json {
      None=>cand.provider=="local",
      Some(raw)=>cand.provider!="local" && source_key(&serde_json::from_str::<Value>(raw)?)?==cand.key,
    };
    if value["id"]!=item.track_id||!valid{return Err(stale())}
    let q=queue::create_queue_tx(tx,None,std::slice::from_ref(item),queue::QueueOrder::Original,Some(queue::QueuePlayMode::Sequential),Some(0),"genre-source",Some(&json!({"requestedSourceId":self.anchor,"sourceId":cand.id,"entityId":self.scope["entityId"]}).to_string()))?;
    token(tx,&self.scope)?;if cancel.load(Ordering::Acquire){return Err(stale())}Ok(q)})
    }
}
