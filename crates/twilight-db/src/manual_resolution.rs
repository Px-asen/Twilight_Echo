//! Keep unresolved local members recoverable in storage without treating their old
//! snapshots as playable rows. Provider snapshots and staged imports follow their
//! own readers; lookup only the missing local IDs of the current manual playlist.
use crate::{
    DbResult,
    identity::{get_logical_track_key, normalize_portable_library_path},
    library::get_track_by_id_conn,
    logical_tracks::{self, Variant},
    music_search::{VersionStamp, read_versions, track_data},
    playlist_migration::source_key,
};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct ManualResolution {
    pub(crate) replacements: HashMap<String, String>,
    pub(crate) hidden: HashSet<String>,
    pub(crate) stamp: VersionStamp,
}

pub(crate) fn resolve(db: &Connection, id: &str) -> DbResult<Option<ManualResolution>> {
    resolve_detached(db, id, false)
}

pub(crate) fn resolve_for_document(db: &Connection, id: &str) -> DbResult<Option<ManualResolution>> {
    resolve_detached(db, id, true)
}

fn resolve_detached(db: &Connection, id: &str, provider_snapshots: bool) -> DbResult<Option<ManualResolution>> {
    let mut detached = db.prepare(
        "SELECT i.entry_id,i.track_id,i.snapshot_json FROM playlist_items i
         WHERE i.playlist_id=?1 AND (?2 OR i.source IN ('','local'))
           AND i.external_entry_json IS NULL
           AND NOT EXISTS(SELECT 1 FROM tracks t WHERE t.id=i.track_id)
         ORDER BY i.position",
    )?;
    let mut rows = detached.query(rusqlite::params![id, provider_snapshots])?;
    let Some(mut row) = rows.next()? else {
        return Ok(None);
    };
    let (stamp, versions) = read_versions(db)?;
    let mut result = ManualResolution {
        replacements: HashMap::new(),
        hidden: HashSet::new(),
        stamp,
    };
    let mut recording = db.prepare_cached(
        "SELECT id FROM tracks WHERE source='local' AND logical_track_key=?1 ORDER BY rowid_seq",
    )?;
    let mut by_paths=db.prepare_cached("SELECT id FROM tracks WHERE source='local' AND portable_path IN (SELECT value FROM json_each(?1)) ORDER BY rowid_seq")?;
    loop {
        let entry: String = row.get(0)?;
        let id: String = row.get(1)?;
        let snapshot: Option<String> = row.get(2)?;
        let s = snapshot
            .as_deref()
            .map(serde_json::from_str::<Value>)
            .transpose()?
            .unwrap_or(Value::Null);
        let selected = if s.is_object() {
            let version = versions.version(&s)?;
            let ids = if let Some(v) = version {
                let paths = v
                    .sources
                    .iter()
                    .filter_map(|key| {
                        let p: Value = serde_json::from_str(key).ok()?;
                        (p[0] == "local")
                            .then(|| p[1].as_str().map(normalize_portable_library_path))
                            .flatten()
                    })
                    .collect::<Vec<_>>();
                by_paths
                    .query_map([serde_json::to_string(&paths)?], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                let key = get_logical_track_key(
                    &id,
                    s["title"].as_str().unwrap_or(""),
                    s["artist"].as_str().unwrap_or(""),
                );
                recording
                    .query_map([key], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            let preferred = version.and_then(|v| v.preferred_source.as_deref());
            let mut best: Option<Variant> = None;
            for candidate in ids {
                let Some(t) = get_track_by_id_conn(db, &candidate)? else {
                    continue;
                };
                let live = track_data(db, &t)?;
                if !logical_tracks::can_share(&s, &live, &versions)?
                    || preferred.is_some() && preferred != Some(source_key(&live)?.as_str())
                {
                    continue;
                }
                let v = Variant::new(live, Some("local"), None, true, 1.)?;
                if best
                    .as_ref()
                    .map(|b| -> DbResult<_> {
                        fn text<'a>(t: &'a Value, k: &str) -> &'a str {
                            t[k].as_str().unwrap_or("")
                        }
                        Ok(logical_tracks::priority(&v, b, &versions)?
                            .then_with(|| {
                                logical_tracks::title_order(
                                    text(&v.track, "title"),
                                    text(&b.track, "title"),
                                )
                            })
                            .then_with(|| {
                                logical_tracks::id_order(text(&v.track, "id"), text(&b.track, "id"))
                            }))
                    })
                    .transpose()?
                    .is_none_or(|o| o.is_lt())
                {
                    best = Some(v);
                }
            }
            best.and_then(|v| v.track["id"].as_str().map(str::to_owned))
        } else {
            None
        };
        if let Some(live) = selected {
            result.replacements.insert(entry, live);
        } else {
            result.hidden.insert(entry);
        }
        match rows.next()? {
            Some(next) => row = next,
            None => break,
        }
    }
    Ok(Some(result))
}
