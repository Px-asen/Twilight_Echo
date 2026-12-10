//! The files workbench keeps Electron issue identities and explicit duplicate evidence.
//! Existing maintenance views retain their own aggregation contract.
use crate::{
    DbError, DbResult, TwilightDb,
    inbox_store::{self, InboxDecisionUpsert, InboxKind, InboxStatus},
    library, music_search,
};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const PAGE_SIZE: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub key: String,
    pub fingerprint: String,
    pub kind: InboxKind,
    pub track: Value,
    pub reason: String,
    #[serde(default)]
    pub status: InboxStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub cover: usize,
    pub tags: usize,
    pub enrichment: usize,
    pub duplicate: usize,
}
impl Counts {
    pub fn total(&self) -> usize {
        self.cover + self.tags + self.enrichment + self.duplicate
    }
    fn add(&mut self, kind: InboxKind) {
        match kind {
            InboxKind::Cover => self.cover += 1,
            InboxKind::Tags => self.tags += 1,
            InboxKind::Enrichment => self.enrichment += 1,
            InboxKind::Duplicate => self.duplicate += 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: String,
    pub library_revision: i64,
    pub revision: i64,
    pub items: Vec<Issue>,
}
impl View {
    pub fn counts(&self, status: InboxStatus) -> Counts {
        let mut out = Counts::default();
        for issue in self.items.iter().filter(|i| i.status == status) {
            out.add(issue.kind)
        }
        out
    }
    pub fn filtered(&self, kind: Option<InboxKind>, status: InboxStatus) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                (v.status == status && kind.is_none_or(|k| k == v.kind)).then_some(i)
            })
            .collect()
    }
}

fn source_issues(tracks: Vec<Value>, duplicates: Option<&Value>) -> DbResult<Vec<Issue>> {
    let input = serde_json::to_string(&json!({"tracks":tracks,"duplicates":duplicates}))?;
    let vm = Runtime::new().map_err(DbError::invalid_arg)?;
    vm.set_memory_limit(64 * 1024 * 1024 + input.len().saturating_mul(16));
    vm.set_max_stack_size(2 * 1024 * 1024);
    let context = Context::full(&vm).map_err(DbError::invalid_arg)?;
    context.with(|cx| {
        cx.eval::<(), _>(include_str!("../assets/library-inbox.js"))
            .catch(&cx)
            .map_err(|e| DbError::invalid_arg(e.to_string()))?;
        let call: Function = cx
            .globals()
            .get("nativeLibraryInbox")
            .map_err(DbError::invalid_arg)?;
        let result: String = call
            .call((input,))
            .catch(&cx)
            .map_err(|e| DbError::invalid_arg(e.to_string()))?;
        serde_json::from_str(&result).map_err(Into::into)
    })
}

/// Capture complete local source records in one WAL snapshot. Duplicate results may
/// only be added for the exact library revision at which their job completed.
pub fn read(db: &TwilightDb, duplicates: Option<(i64, &Value)>) -> DbResult<View> {
    let decisions = inbox_store::load_decisions(db)?;
    let (library_revision, tracks) = db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let revision = library::get_browse_revision_conn(&tx, "library")?;
        if let Some((expected, _)) = duplicates
            && expected != revision
        {
            return Err(DbError::StaleRevision {
                expected,
                actual: revision,
            });
        }
        let ids = tx
            .prepare("SELECT rowid_seq FROM tracks WHERE source='local' ORDER BY rowid_seq")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        let mut tracks = Vec::with_capacity(ids.len());
        for batch in ids.chunks(200) {
            for track in library::hydrate_rowids_in_order(&tx, batch)? {
                let source: Option<String> = tx
                    .query_row(
                        "SELECT source_payload_json FROM track_ext WHERE track_id=?",
                        [&track.id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                let mut value = music_search::track_data_with_payload(&track, source.as_deref())?;
                let source: Value = source
                    .map(|v| serde_json::from_str(&v))
                    .transpose()?
                    .unwrap_or(Value::Null);
                // Optional absent fields are significant in the original decision
                // fingerprint. Preserve absence when the native indexed value is empty.
                for (field, indexed) in [
                    ("genre", &track.genre),
                    ("albumArtist", &track.album_artist),
                ] {
                    if indexed.is_empty() {
                        match source.get(field) {
                            None => {
                                value.as_object_mut().unwrap().remove(field);
                            }
                            Some(Value::Null) => value[field] = Value::Null,
                            Some(_) => value[field] = json!(indexed),
                        }
                    } else {
                        value[field] = json!(indexed);
                    }
                }
                value["trackNumber"] = json!(track.track_number);
                value["discNumber"] = json!(track.disc_number);
                // Indexed added_at is synthesized on insertion when an imported
                // record omits it. That timestamp is not original file metadata.
                // Keep the retained source field (including explicit null/zero).
                if source.is_object() {
                    if let Some(added) = source.get("addedAt") {
                        value["addedAt"] = added.clone();
                    } else {
                        value.as_object_mut().unwrap().remove("addedAt");
                    }
                } else if track.added_at != 0 {
                    value["addedAt"] = json!(track.added_at)
                }
                if !value["size"].is_number() {
                    value["size"] = json!(
                        tx.query_row(
                            "SELECT size FROM physical_files WHERE file_key=?",
                            [&track.file_key],
                            |r| r.get::<_, i64>(0)
                        )
                        .optional()?
                        .unwrap_or(0)
                    )
                }
                tracks.push(value)
            }
        }
        tx.commit()?;
        Ok((revision, tracks))
    })?;
    let mut items = source_issues(tracks, duplicates.map(|(_, v)| v))?;
    for issue in &mut items {
        issue.status = decisions
            .decisions
            .get(&issue.key)
            .filter(|d| d.fingerprint == issue.fingerprint)
            .map_or(InboxStatus::Pending, |d| d.status);
    }
    Ok(View {
        id: uuid::Uuid::new_v4().to_string(),
        library_revision,
        revision: decisions.revision,
        items,
    })
}

/// Mark only captured issue indexes, in the same transaction that checks the
/// source library and decision revisions. No track or physical file is changed.
pub fn mark(
    db: &TwilightDb,
    view: &View,
    indexes: &[usize],
    status: InboxStatus,
) -> DbResult<View> {
    if indexes.len() > 128 {
        return Err(DbError::invalid_arg("每次最多标记128个整理项"));
    }
    let current = inbox_store::load_decisions(db)?;
    let mut order = current
        .decisions
        .values()
        .map(|d| d.order_seq)
        .max()
        .unwrap_or(0);
    let mut seen = HashSet::new();
    let mut updates = vec![];
    for &index in indexes {
        if !seen.insert(index) {
            continue;
        }
        let issue = view
            .items
            .get(index)
            .ok_or_else(|| DbError::invalid_arg("整理问题不存在，请刷新"))?;
        order += 1;
        updates.push(InboxDecisionUpsert {
            issue_key: issue.key.clone(),
            fingerprint: issue.fingerprint.clone(),
            status,
            order_seq: order,
        });
    }
    let state = inbox_store::write_file_decisions(
        db,
        view.revision,
        view.library_revision,
        &updates,
        library::now_epoch_ms(),
    )?;
    let mut next = view.clone();
    next.revision = state.revision;
    let statuses: HashMap<&str, _> = state
        .decisions
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    for issue in &mut next.items {
        issue.status = statuses
            .get(issue.key.as_str())
            .filter(|d| d.fingerprint == issue.fingerprint)
            .map_or(InboxStatus::Pending, |d| d.status)
    }
    Ok(next)
}
