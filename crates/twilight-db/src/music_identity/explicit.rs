//! The write path shared by the native matchers that confirm identities from exact IDs in the
//! files (Apple store IDs, ISRCs). A confirmation mirrors an automatic decision of the metadata
//! owner, so the review UI, history, detach and personal-data carry-over treat these links like
//! any other, and enrichment follows the target's references.
use super::impact::Domain;
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;

/// Same eligibility as the automatic scheduler.
pub(super) const SCOPE: &str = "?1 AND EXISTS(SELECT 1 FROM metadata_identification_schedule q WHERE q.entity_id=e.id AND q.origin='new') OR ?2 AND EXISTS(SELECT 1 FROM native_metadata_history_catalog h WHERE h.id=e.id AND h.rowid<=CAST((SELECT value FROM metadata_identification_schedule_state WHERE key='history_horizon') AS INTEGER))";
pub(super) const ACTIVE: &str = "s.availability<>'missing' AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id) AND (s.provider<>'local' OR EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id))";

/// The automatic identification scopes the user enabled, with the scheduler's meaning: new
/// imports are entities scheduled as new, history is the library up to its recorded horizon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentityScope {
    pub new_imports: bool,
    pub history: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityReport {
    /// Unresolved entries that are now linked.
    pub confirmed: usize,
    /// Confirmed entries whose identity gained the reference.
    pub attached: usize,
    /// Entries with evidence that were left alone: conflicting IDs, a user decision, or a
    /// personal rating or preference conflict that needs review.
    pub skipped: usize,
}

pub fn norm(s: &str) -> String {
    let s: String = s.nfkc().collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}
/// An artist name without the part in brackets that ends it, folded like [`norm`]. Credits
/// write an artist as "Name (Alias)", or add the group or label the same way, so
/// "黒魔 (Chroma)" and "ryo (supercell)" are the artists "黒魔" and "ryo". Brackets that name
/// someone else keep the name whole: a featured artist "(feat. X)", or the voice actor of a
/// character "(CV: X)". `None` when the name does not end in such a part.
pub fn bare(s: &str) -> Option<String> {
    let n = norm(s);
    let (open, close) = match n.chars().last()? {
        ')' => ('(', ')'),
        ']' => ('[', ']'),
        _ => return None,
    };
    let at = n.rfind(open)?;
    let inner = n[at + 1..n.len() - 1].trim();
    if inner.contains([open, close]) {
        return None;
    }
    let name = n[..at].trim_end();
    let someone_else = ["cv", "c.v", "vo", "feat", "featuring", "ft", "with", "vs"]
        .iter()
        .any(|p| {
            inner
                .strip_prefix(p)
                .is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
        });
    (!inner.is_empty() && !name.is_empty() && !someone_else).then(|| name.to_owned())
}
/// Whether two artist names are spelled alike apart from width, case and spacing, counting a
/// name and the same name with an alias in brackets after it as one ([`bare`]).
pub fn alike(a: &str, b: &str) -> bool {
    let (ka, kb) = (norm(a), norm(b));
    if ka.is_empty() || kb.is_empty() {
        return false;
    }
    let (ba, bb) = (bare(a), bare(b));
    ka == kb
        || ba.as_ref() == Some(&kb)
        || bb.as_ref() == Some(&ka)
        || ba.is_some() && ba == bb
}
/// The library is between projections, or the user enabled no automatic scope.
pub(super) fn closed(c: &Connection, scope: IdentityScope) -> DbResult<bool> {
    let barrier: String =
        c.query_row("SELECT reason FROM native_metadata_auto_barrier", [], |r| r.get(0))?;
    Ok(!barrier.is_empty() || !(scope.new_imports || scope.history))
}
/// The artist credits of a source payload, as the catalog indexed them, so slot numbers line
/// up with its aliases.
pub(super) fn credited(t: &Value) -> Vec<Value> {
    t["artists"]
        .as_array()
        .filter(|a| !a.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            vec![if let Some(v) = t.get("artist") {
                json!({"name":v})
            } else {
                json!({})
            }]
        })
}

pub(super) struct Link {
    pub id: String,
    pub revision: i64,
    pub target: Option<String>,
    pub state: String,
}
pub(super) fn link(c: &Connection, id: &str) -> DbResult<Option<Link>> {
    Ok(c.query_row(
        "SELECT id,revision,target_id,state FROM metadata_identity_links WHERE entity_id=?",
        [id],
        |r| {
            Ok(Link {
                id: r.get(0)?,
                revision: r.get(1)?,
                target: r.get(2)?,
                state: r.get(3)?,
            })
        },
    )
    .optional()?)
}
/// Whether this entry still needs evidence from `provider`: unresolved (`Some(true)`), or
/// confirmed to an identity without a reference of that provider and kind (`Some(false)`).
/// Detached entries are a user decision.
pub(super) fn wanted(
    c: &Connection,
    id: &str,
    kind: CatalogKind,
    provider: &str,
) -> DbResult<Option<bool>> {
    Ok(match link(c, id)? {
        None => Some(true),
        Some(l) if l.state == "unresolved" => Some(true),
        Some(l) if l.state == "confirmed" => {
            let carried: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM metadata_identity_refs WHERE target_id=? AND provider=? AND kind=?)",
                params![l.target, provider, kind.as_str()],
                |r| r.get(0),
            )?;
            (!carried).then_some(false)
        }
        Some(_) => None,
    })
}
/// Same key the metadata owner derives, so a later publish of this reference merges.
pub(super) fn candidate_key(r: &ExternalReference) -> String {
    let one = json!([r.provider, r.kind.as_str(), r.id_type, r.value]).to_string();
    json!([r.provider.to_lowercase(), [one]]).to_string()
}

/// What one matcher proved about one entry.
pub(super) struct Claim {
    pub provider: &'static str,
    pub id_type: &'static str,
    pub value: String,
    pub name: String,
    pub summary: &'static str,
    /// The owner's evidence origin: `explicit_id` or `cross_reference`.
    pub origin: &'static str,
    pub rule: &'static str,
    pub matcher: &'static str,
    pub matches: BTreeSet<&'static str>,
    pub sources: BTreeSet<String>,
    pub provenance: Value,
}
impl Claim {
    fn reference(&self, kind: CatalogKind) -> ExternalReference {
        ExternalReference {
            provider: self.provider.into(),
            kind,
            id_type: self.id_type.into(),
            value: self.value.clone(),
        }
    }
}
pub(super) enum Verdict {
    Proven(Claim),
    /// The evidence names more than one identity.
    Conflict,
    Unproven,
}

/// One native matcher over the library. `entries` reloads its view inside each write
/// transaction; `prove` judges one of the returned entries against that view.
pub(super) trait Matcher: Send {
    const PROVIDER: &'static str;
    fn entries(&mut self, tx: &Transaction<'_>) -> DbResult<Vec<(String, CatalogKind)>>;
    fn prove(&mut self, tx: &Transaction<'_>, id: &str, kind: CatalogKind) -> DbResult<Verdict>;
}

/// Confirms every entry whose evidence proves one identity.
pub(super) fn confirm<M: Matcher>(db: &TwilightDb, m: &mut M, now: i64) -> DbResult<IdentityReport> {
    let mut report = IdentityReport::default();
    let mut skipped = BTreeSet::new();
    // Short write transactions, so a first pass over a large library never holds the
    // database for long. Each full batch settles entries for good, so this terminates.
    while db.write(|tx| batch(tx, m, now, &mut report, &mut skipped))? {}
    report.skipped = skipped.len();
    Ok(report)
}
const BATCH: usize = 256;
fn batch<M: Matcher>(
    tx: &Transaction<'_>,
    m: &mut M,
    now: i64,
    report: &mut IdentityReport,
    skipped: &mut BTreeSet<String>,
) -> DbResult<bool> {
    let entries = m.entries(tx)?;
    let kinds: HashMap<&str, CatalogKind> = entries.iter().map(|(i, k)| (i.as_str(), *k)).collect();
    // Attach references to existing identities first, so unresolved duplicates of the same
    // artist or album join that identity instead of starting a second one.
    let mut order = Vec::new();
    for (id, kind) in &entries {
        if let Some(unresolved) = wanted(tx, id, *kind, M::PROVIDER)? {
            order.push((unresolved, id));
        }
    }
    order.sort();
    let mut changed = 0;
    for (_, id) in order {
        if changed == BATCH {
            break;
        }
        let kind = kinds[id.as_str()];
        // A sibling settled earlier in this pass may have satisfied this entry already.
        let Some(unresolved) = wanted(tx, id, kind, M::PROVIDER)? else {
            continue;
        };
        let settled = match m.prove(tx, id, kind)? {
            Verdict::Proven(p) if !unresolved && !siblings_agree(tx, m, &kinds, id, &p)? => {
                Settled::Skipped
            }
            Verdict::Proven(p) => settle(tx, id, kind, p, now)?,
            Verdict::Conflict => Settled::Skipped,
            Verdict::Unproven => Settled::Unchanged,
        };
        match settled {
            Settled::Linked => report.confirmed += 1,
            Settled::Attached => report.attached += 1,
            Settled::Skipped => {
                skipped.insert(id.clone());
                continue;
            }
            Settled::Unchanged => continue,
        }
        changed += 1;
    }
    if changed > 0 {
        crate::library::bump_browse_revision_tx(tx, "metadata", now)?;
    }
    Ok(changed == BATCH)
}
/// A reference attached to a confirmed identity speaks for every entry confirmed to it, so no
/// other entry of that identity may prove a different one.
fn siblings_agree<M: Matcher>(
    tx: &Transaction<'_>,
    m: &mut M,
    kinds: &HashMap<&str, CatalogKind>,
    id: &str,
    p: &Claim,
) -> DbResult<bool> {
    let siblings: Vec<String> = tx
        .prepare_cached("SELECT entity_id FROM metadata_identity_links WHERE state='confirmed' AND target_id=(SELECT target_id FROM metadata_identity_links WHERE entity_id=?1) AND entity_id<>?1")?
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for s in siblings {
        let Some(kind) = kinds.get(s.as_str()) else {
            continue;
        };
        match m.prove(tx, &s, *kind)? {
            Verdict::Proven(o) if o.value != p.value || o.id_type != p.id_type => return Ok(false),
            Verdict::Conflict => return Ok(false),
            _ => {}
        }
    }
    Ok(true)
}

pub(super) enum Settled {
    Linked,
    Attached,
    Unchanged,
    Skipped,
}
pub(super) fn settle(
    tx: &Transaction<'_>,
    id: &str,
    kind: CatalogKind,
    p: Claim,
    now: i64,
) -> DbResult<Settled> {
    let current = link(tx, id)?;
    let attach = match current.as_ref().map(|l| l.state.as_str()) {
        None | Some("unresolved") => false,
        Some("confirmed") => true,
        Some(_) => return Ok(Settled::Unchanged),
    };
    let r = p.reference(kind);
    let suppressed: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM metadata_identity_suppressions WHERE entity_id=? AND kind=? AND provider=? AND id_type=? AND value=?)",params![id,kind.as_str(),r.provider,r.id_type,r.value],|x|x.get(0))?;
    let key = candidate_key(&r);
    let prior: Option<(String, String, i64)> = tx.query_row("SELECT id,state,revision FROM metadata_identity_candidates WHERE entity_id=? AND kind=? AND candidate_key=?",params![id,kind.as_str(),key],|x|Ok((x.get(0)?,x.get(1)?,x.get(2)?))).optional()?;
    // A rejected or superseded receipt of this very reference is the user's decision.
    if suppressed || prior.as_ref().is_some_and(|(_, s, _)| s != "candidate") {
        return Ok(Settled::Skipped);
    }
    let owner: Option<String> = tx.query_row("SELECT target_id FROM metadata_identity_refs WHERE provider=? AND kind=? AND id_type=? AND value=?",params![r.provider,kind.as_str(),r.id_type,r.value],|x|x.get(0)).optional()?;
    let same_provider = |t: &str| -> DbResult<Vec<ExternalReference>> {
        Ok(review::refs(tx, Some(t))?
            .into_iter()
            .filter(|x| x.provider == r.provider && x.id_type == r.id_type)
            .collect())
    };
    let link_id = current
        .as_ref()
        .map(|l| l.id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let link_revision = current.as_ref().map_or(0, |l| l.revision);
    let target = if attach {
        let Some(t) = current.as_ref().and_then(|l| l.target.clone()) else {
            return Ok(Settled::Skipped);
        };
        // Owned by another identity, or this identity already holds another ID of the provider.
        if owner.is_some() || !same_provider(&t)?.is_empty() {
            return Ok(Settled::Skipped);
        }
        t
    } else {
        if let Some(t) = &owner {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM identity_targets WHERE id=? AND kind=?)",
                params![t, kind.as_str()],
                |x| x.get(0),
            )?;
            if !exists || same_provider(t)?.iter().any(|x| x.value != r.value) {
                return Ok(Settled::Skipped);
            }
        }
        let rating = Domain::Rating.impact(tx, id, kind, owner.as_deref(), &[])?;
        let preference = Domain::Preference.impact(
            tx,
            id,
            kind,
            owner.as_deref(),
            std::slice::from_ref(&r),
        )?;
        if rating.as_ref().is_some_and(|i| i.conflict)
            || preference.as_ref().is_some_and(|i| i.conflict)
        {
            return Ok(Settled::Skipped);
        }
        let t = owner
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        tx.execute(
            "INSERT OR IGNORE INTO metadata_identity_links VALUES(?,?,?,0,NULL,'unresolved')",
            params![link_id, id, kind.as_str()],
        )?;
        Domain::Rating.apply(tx, kind, &t, rating.as_ref(), None, now)?;
        Domain::Preference.apply(tx, kind, &t, preference.as_ref(), None, now)?;
        t
    };
    let (cid, revision) = match prior {
        Some((cid, _, rev)) => (cid, rev + 1),
        None => (uuid::Uuid::new_v4().to_string(), 1),
    };
    let sources: Vec<&String> = p.sources.iter().take(64).collect();
    let mut candidate = json!({
        "id":cid,"entityId":id,"kind":kind.as_str(),"provider":p.provider,"name":p.name,
        "summary":p.summary,"references":[r],
        "evidence":{"origin":p.origin,"matches":p.matches,"missing":[],"conflicts":[],
            "incomplete":false,"provenance":p.provenance.to_string(),
            "verification":{"method":p.rule,"reference":r,"sourceIds":sources}},
        "matcherVersion":p.matcher,"inputVersion":input::version(tx, id)?,
        "linkRevision":link_revision,"revision":revision,"state":"confirmed","suppressed":false,
        "createdAt":now,"updatedAt":now
    });
    tx.execute("INSERT INTO metadata_identity_candidates(id,entity_id,kind,candidate_key,state,revision,payload) VALUES(?1,?2,?3,?4,'confirmed',?5,?6) ON CONFLICT(entity_id,kind,candidate_key) DO UPDATE SET state='confirmed',revision=excluded.revision,payload=excluded.payload",params![cid,id,kind.as_str(),key,revision,candidate.to_string()])?;
    tx.execute(
        "INSERT OR IGNORE INTO identity_targets VALUES(?1,'internal',?2,?1,?3)",
        params![target, kind.as_str(), p.name],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO metadata_identity_refs VALUES(?,?,?,?,?)",
        params![r.provider, kind.as_str(), r.id_type, r.value, target],
    )?;
    tx.execute(
        "UPDATE metadata_identity_links SET target_id=?,state='confirmed',revision=revision+1 WHERE id=?",
        params![target, link_id],
    )?;
    let mut decision = json!({"mode":"automatic","rule":p.rule});
    let all = review::refs(tx, Some(&target))?;
    if attach {
        decision["attachToCurrent"] = json!(true);
        candidate["references"] = json!(all);
    }
    candidate["decision"] = decision;
    let audit = candidate.to_string();
    if kind == CatalogKind::Artist {
        let mb = all
            .iter()
            .find(|r| r.provider == "musicbrainz" && r.id_type == "mbid")
            .map_or("", |r| &r.value);
        tx.execute(
            "INSERT OR IGNORE INTO metadata_subjects(id) VALUES(?)",
            [id],
        )?;
        tx.execute("UPDATE metadata_subjects SET target_id=?,mbid=?,state='confirmed',revision=revision+1 WHERE id=?",params![target,mb,id])?;
        tx.execute("INSERT INTO metadata_link_history(entity_id,target_id,mbid,state,evidence,changed_at) VALUES(?,?,?,'confirmed',?,?)",params![id,target,mb,audit,now])?;
        // Every credit already confirmed to this artist now reaches the same MusicBrainz entry.
        if !mb.is_empty() {
            tx.execute("UPDATE metadata_subjects SET mbid=?2,revision=revision+1 WHERE target_id=?1 AND state='confirmed' AND mbid IS NOT ?2",params![target,mb])?;
        }
    }
    review::settle(tx, id, Some(&cid), true, now)?;
    tx.execute("INSERT INTO metadata_identity_history(link_id,candidate_id,state,target_id,evidence,changed_at) VALUES(?,?,'confirmed',?,?,?)",params![link_id,cid,target,audit,now])?;
    tx.execute("INSERT INTO metadata_identification_schedule(entity_id,origin) SELECT id,'history' FROM catalog_entities WHERE id=?1 OR id IN (SELECT entity_id FROM metadata_identity_links WHERE target_id=?2 AND state='confirmed') ON CONFLICT(entity_id) DO UPDATE SET dirty=1",params![id,target])?;
    Ok(if attach {
        Settled::Attached
    } else {
        Settled::Linked
    })
}

#[cfg(test)]
mod tests {
    use super::{alike, bare};

    #[test]
    fn an_alias_or_group_in_brackets_leaves_the_name() {
        assert_eq!(bare("黒魔 (Chroma)").as_deref(), Some("黒魔"));
        assert_eq!(bare("ryo（supercell）").as_deref(), Some("ryo"));
        assert_eq!(bare("Ryosuke Sonehara [U/M/A/A Inc.]").as_deref(), Some("ryosuke sonehara"));
        assert_eq!(bare("EB(aka EarBreaker)").as_deref(), Some("eb"));
        for whole in [
            "Alice",
            "(Alice)",
            "Alice ()",
            "後藤ひとり (CV:青山吉能)",
            "東海林桃々子 (CV : Mone)",
            "Kaguya(cv.Yuko Natsuyoshi)",
            "Carol (feat. Dan)",
            "Carol (ft. Dan)",
            "A (B (C))",
        ] {
            assert_eq!(bare(whole), None, "{whole}");
        }
        // A word that only starts like "cv" or "ft" is an alias like any other.
        assert_eq!(bare("Alice (FTISLAND)").as_deref(), Some("alice"));
    }

    #[test]
    fn names_alike_with_or_without_the_brackets() {
        assert!(alike("黒魔 (Chroma)", "黒魔"));
        assert!(alike("黒魔", "黒魔（Chroma）"));
        assert!(alike("void (Mournfinale)", "VOID"));
        assert!(!alike("void (Mournfinale)", "Mournfinale"));
        assert!(!alike("かぐや (CV: 夏吉ゆうこ)", "かぐや"));
        assert!(!alike("", ""));
    }
}
