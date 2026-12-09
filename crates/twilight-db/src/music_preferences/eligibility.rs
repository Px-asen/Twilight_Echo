//! Recommendation-only filtering. A missing source is not imported and display labels are never evidence.
use crate::{
    DbError, DbResult, TwilightDb,
    personal::build_target_key,
    personal_target::resolve,
    playlist_migration::{source_key, track_source},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

fn native_id(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(_) => Some(crate::playlist_migration::selector_json(v)),
        _ => None,
    }
}
fn add_native(
    c: &Connection,
    keys: &mut HashSet<String>,
    provider: &str,
    kind: &str,
    id: &str,
) -> DbResult<()> {
    if provider == "local" || id.is_empty() {
        return Ok(());
    }
    let alias = if kind == "release" {
        json!(["album", provider, format!("id:{}", id.trim())])
    } else {
        json!([provider, id])
    }
    .to_string();
    let entity: Option<String> = c
        .query_row(
            "SELECT entity_id FROM catalog_aliases WHERE namespace=?1 AND key=?2",
            params![format!("source.{kind}"), alias],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(entity) = entity {
        let target = resolve(c, &entity, kind)?;
        if kind != "artist" || target.scope == "identity" {
            keys.insert(target.key);
        }
        return Ok(());
    }
    let target:Option<String>=c.query_row("SELECT r.target_id FROM metadata_identity_refs r WHERE r.provider=?1 AND r.kind=?2 AND r.id_type='native' AND r.value=?3
      AND EXISTS(SELECT 1 FROM metadata_identity_links l WHERE l.target_id=r.target_id AND l.kind=r.kind AND l.state='confirmed')",params![provider,kind,id],|r|r.get(0)).optional()?;
    if let Some(target) = target {
        keys.insert(build_target_key("identity", kind, &target));
    }
    Ok(())
}
fn allowed(c: &Connection, track: &Value) -> DbResult<bool> {
    let id = track["id"]
        .as_str()
        .ok_or_else(|| DbError::invalid_arg("候选曲目缺少身份"))?;
    let provider = track_source(id, track);
    let source: Option<(String, String, Option<String>)> = c
        .query_row(
            "SELECT id,recording_id,release_id FROM catalog_sources WHERE source_key=?1",
            [source_key(track)?],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let mut keys = HashSet::new();
    if let Some((source, recording, release)) = source {
        keys.insert(resolve(c, &recording, "recording")?.key);
        if let Some(release) = release {
            keys.insert(resolve(c, &release, "release")?.key);
        }
        let mut st=c.prepare_cached("SELECT a.artist_id FROM catalog_source_artists a JOIN metadata_identity_links l ON l.entity_id=a.artist_id AND l.kind='artist' AND l.state='confirmed' WHERE a.source_id=?1")?;
        for artist in st.query_map([source], |r| r.get::<_, String>(0))? {
            keys.insert(resolve(c, &artist?, "artist")?.key);
        }
    } else if provider != "local" {
        let provider_id = id.strip_prefix(&format!("{provider}:")).unwrap_or(id);
        let recording = if provider == "ncm" {
            native_id(&track["ncmSongId"])
        } else {
            None
        };
        add_native(
            c,
            &mut keys,
            &provider,
            "recording",
            recording.as_deref().unwrap_or(provider_id),
        )?;
        if let Some(id) = native_id(&track["albumId"]) {
            add_native(c, &mut keys, &provider, "release", &id)?;
        }
        if let Some(artists) = track["artists"].as_array() {
            for a in artists {
                if let Some(id) = native_id(&a["id"]) {
                    add_native(c, &mut keys, &provider, "artist", &id)?;
                }
            }
        }
    }
    let mut pref =
        c.prepare_cached("SELECT state FROM personal_preference_values WHERE target_key=?1")?;
    for key in keys {
        if pref
            .query_row([key], |r| r.get::<_, String>(0))
            .optional()?
            .as_deref()
            == Some("ban")
        {
            return Ok(false);
        }
    }
    Ok(true)
}
fn bound(n: usize) -> DbResult<()> {
    if n > 200 {
        Err(DbError::invalid_arg("自动选曲偏好检查每批最多 200 首"))
    } else {
        Ok(())
    }
}
pub fn automatic_eligibility(db: &TwilightDb, tracks: &[Value]) -> DbResult<Vec<bool>> {
    bound(tracks.len())?;
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let output = tracks
            .iter()
            .map(|t| allowed(&tx, t))
            .collect::<DbResult<_>>()?;
        tx.commit()?;
        Ok(output)
    })
}
/// Read an already-opened database with zero migrations/writes. The audit caller opens it read-only.
pub fn automatic_eligibility_for_local_ids(c: &Connection, ids: &[String]) -> DbResult<Vec<bool>> {
    bound(ids.len())?;
    let tx = c.unchecked_transaction()?;
    let mut output = Vec::with_capacity(ids.len());
    for id in ids {
        let row = crate::library::get_track_by_id_conn(&tx, id)?
            .ok_or_else(|| DbError::NotFound(id.clone()))?;
        output.push(allowed(&tx, &crate::music_search::track_data(&tx, &row)?)?);
    }
    tx.commit()?;
    Ok(output)
}
