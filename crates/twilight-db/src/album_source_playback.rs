//! The scope is re-evaluated at selection and at the final queue adoption. Only a
//! manually linked *recording* can supply a fallback. Album labels never imply a match.
use super::*;
use crate::{
    playlist_migration::source_key,
    queue::{LibraryQueueSnapshot, QueueInsertItem},
    version_store,
};
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub entity_id: String,
    pub release_id: String,
    pub token: Token,
}
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub provider: String,
    key: String,
}
#[derive(Clone, Debug)]
pub struct Plan {
    scope: Scope,
    anchor: String,
    rules: version_store::Snapshot,
    pub version_id: Option<String>,
    candidates: Vec<Candidate>,
}
impl Plan {
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
}
fn in_scope(c: &Connection, s: &Scope, id: &str) -> DbResult<bool> {
    Ok(c.prepare_cached(&sql(
        "SELECT 1 FROM album_project_sources WHERE release_group=? AND id=? LIMIT 1",
    ))?
    .query_row(params![s.entity_id, s.release_id, id], |_| Ok(()))
    .optional()?
    .is_some())
}
impl Browser {
    pub fn plan(
        &self,
        scope: &Scope,
        anchor: &str,
        unified: bool,
        provider_order: &[String],
    ) -> DbResult<Plan> {
        valid(&scope.entity_id, 128)?;
        valid(&scope.release_id, 256)?;
        valid(anchor, 128)?;
        let mut seen = std::collections::HashSet::new();
        if provider_order.len() > 128
            || provider_order.iter().any(|s| {
                s.is_empty()
                    || s.len() > 128
                    || !s.as_bytes()[0].is_ascii_alphanumeric()
                    || !s.bytes().all(|c| {
                        c.is_ascii_digit() || c.is_ascii_lowercase() || b"._:-".contains(&c)
                    })
                    || !seen.insert(s)
            })
        {
            return Err(DbError::invalid_arg("来源顺序无效"));
        }
        self.snapshot(Some(&scope.token),|c,_|{
        if !in_scope(c,scope,anchor)?{return Err(stale())}
        let key:String=c.query_row("SELECT source_key FROM catalog_sources WHERE id=?",[anchor],|r|r.get(0))?;
        let rules=version_store::read_conn(c,&self.db)?;
        let d=&rules.graph.tracks;
        let current=unified.then(||d.versions.iter().find(|v|v.sources.contains(&key))).flatten();
        let family=current.and_then(|v|d.families.iter().find(|f|f.versions.contains(&v.id)));
        let selected=family.and_then(|f|f.preferred_version.as_ref()).and_then(|id|d.versions.iter().find(|v|&v.id==id)).or(current);
        let source_keys=selected.map_or_else(||vec![key],|v|v.sources.clone());
        let preferred=selected.and_then(|v|v.preferred_source.as_ref());
        let version_id=selected.map(|v|v.id.clone());
        let order=provider_order.iter().enumerate().map(|(i,p)|(p.as_str(),i)).collect::<std::collections::HashMap<_,_>>();
        let mut st=c.prepare_cached(&sql("SELECT c.id,c.provider,c.source_key,CAST(a.value AS INTEGER)
          FROM album_project_sources s JOIN catalog_sources c ON c.id=s.id LEFT JOIN catalog_state a ON a.key='membership_added:'||c.id
          WHERE s.release_group=? AND c.source_key IN(SELECT value FROM json_each(?))"))?;
        let mut rows=st.query_map(params![scope.entity_id,scope.release_id,serde_json::to_string(&source_keys)?],|r|{
            Ok((Candidate{id:r.get(0)?,provider:r.get(1)?,key:r.get(2)?},r.get::<_,Option<i64>>(3)?))
        })?.collect::<Result<Vec<_>,_>>()?;
        rows.sort_by(|(a,at),(b,bt)| (Some(&b.key)==preferred).cmp(&(Some(&a.key)==preferred))
            .then_with(||order.get(a.provider.as_str()).copied().unwrap_or(order.len()).cmp(&order.get(b.provider.as_str()).copied().unwrap_or(order.len())))
            .then_with(||at.unwrap_or(i64::MAX).cmp(&bt.unwrap_or(i64::MAX)))
            .then_with(||a.id.encode_utf16().cmp(b.id.encode_utf16())));
        Ok(Plan{scope:scope.clone(),anchor:anchor.into(),rules,version_id,candidates:rows.into_iter().map(|(c,_)|c).collect()})
    })
    }
    fn resolve(c: &Connection, plan: &Plan, candidate: &Candidate) -> DbResult<Option<Value>> {
        version_store::fence(c, &plan.rules)?;
        if !in_scope(c, &plan.scope, &candidate.id)? {
            return Err(stale());
        }
        let value = crate::catalog::resolve_source_conn(c, &candidate.id)?;
        if let Some(v) = &value
            && source_key(v)? != candidate.key
        {
            return Err(DbError::invalid_arg("来源身份已变化"));
        }
        Ok(value)
    }
    pub fn candidate_track(&self, plan: &Plan, index: usize) -> DbResult<Option<Value>> {
        let candidate = plan
            .candidates
            .get(index)
            .ok_or_else(|| DbError::invalid_arg("来源索引无效"))?;
        self.snapshot(Some(&plan.scope.token), |c, _| {
            Self::resolve(c, plan, candidate)
        })
    }
    pub fn create_source_queue(
        &self,
        plan: &Plan,
        index: usize,
        item: &QueueInsertItem,
        cancel: &AtomicBool,
    ) -> DbResult<LibraryQueueSnapshot> {
        let candidate = plan
            .candidates
            .get(index)
            .ok_or_else(|| DbError::invalid_arg("来源索引无效"))?;
        self.db.write_raw(|c|{
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ctx=self.context.read();
        Self::token(&tx,&ctx,Some(&plan.scope.token))?;
        let v=Self::resolve(&tx,plan,candidate)?.ok_or_else(stale)?;
        if v["id"]!=item.track_id{return Err(stale())}
        if let Some(raw)=item.snapshot_json.as_ref() && source_key(&serde_json::from_str(raw)?)?!=candidate.key{return Err(stale())}
        let check=||if cancel.load(Ordering::Acquire)||plan.scope.token.expires_at.is_some_and(|e|e<=now_epoch_ms()){Err(stale())}else{Ok(())};
        check()?;
        let q=crate::queue::create_queue_tx(&tx,None,std::slice::from_ref(item),crate::queue::QueueOrder::Original,Some(crate::queue::QueuePlayMode::Sequential),Some(0),"release-source",Some(&serde_json::json!({"requestedSourceId":plan.anchor,"sourceId":candidate.id,"releaseId":plan.scope.release_id}).to_string()))?;
        check()?;tx.commit()?;Ok(q)
    })
    }
}
