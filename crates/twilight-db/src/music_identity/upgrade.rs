//! Before schema 13 a native rescan could change the matcher inputs without advancing
//! the imported revision. Do not authorize an archived decision against those changed inputs.
use super::*;
use std::collections::{HashMap, HashSet};
type Owners = HashMap<String, HashSet<String>>;
fn owner(map: &mut Owners, source: &str, id: &str) {
    map.entry(source.into()).or_default().insert(id.into());
}
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|b| same(v, b)))
        }
        _ => a == b,
    }
}
pub(crate) fn reconcile_schema12(c: &Connection) -> DbResult<()> {
    let mut st=c.prepare("SELECT entity_id FROM metadata_identity_candidates UNION SELECT entity_id FROM metadata_identity_links l WHERE EXISTS(SELECT 1 FROM metadata_identity_history h WHERE h.link_id=l.id)")?;
    let reviewing: HashSet<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    if reviewing.is_empty() {
        return Ok(());
    }
    let mut owners = Owners::new();
    let mut old_artists = Owners::new();
    let mut old_projects = Owners::new();
    let mut touched = HashSet::new();
    let ids = serde_json::to_string(&reviewing)?;
    let mut st=c.prepare("SELECT b.source_id,b.entity_id FROM json_each(?) r JOIN catalog_native_entity_sources b ON b.entity_id=r.value")?;
    let mut rows = st.query([ids])?;
    while let Some(r) = rows.next()? {
        owner(
            &mut owners,
            &r.get::<_, String>(0)?,
            &r.get::<_, String>(1)?,
        );
    }
    let mut st=c.prepare("SELECT table_name,applied_json FROM catalog_import_rows WHERE table_name IN ('catalog_source_artists','catalog_release_projects')")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let edge: Vec<String> = serde_json::from_str(&r.get::<_, String>(1)?)?;
        if edge.len() == 2 && reviewing.contains(&edge[1]) {
            owner(
                if r.get::<_, String>(0)? == "catalog_source_artists" {
                    &mut old_artists
                } else {
                    &mut old_projects
                },
                &edge[0],
                &edge[1],
            );
        }
    }
    // Use each import's saved source row, not the user's possibly unavailable old library.
    let mut seen = HashSet::new();
    let mut st = c.prepare(
        "SELECT applied_json FROM catalog_import_rows WHERE table_name='catalog_sources'",
    )?;
    let mut live=c.prepare("SELECT source_key,provider,track_id,recording_id,release_id,album_key,payload,availability FROM catalog_sources WHERE id=?")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let a: Value = serde_json::from_str(&r.get::<_, String>(0)?)?;
        let Some(src) = a[0].as_str() else { continue };
        seen.insert(src.to_owned());
        let mut affected = owners.get(src).cloned().unwrap_or_default();
        for n in [4, 5] {
            if let Some(id) = a[n].as_str().filter(|id| reviewing.contains(*id)) {
                affected.insert(id.into());
            }
        }
        affected.extend(old_artists.get(src).into_iter().flatten().cloned());
        if let Some(release) = a[5].as_str() {
            affected.extend(old_projects.get(release).into_iter().flatten().cloned());
        }
        if affected.is_empty() {
            continue;
        }
        let live: Option<Vec<Option<String>>> = live
            .query_row([src], |r| (0..8).map(|i| r.get(i)).collect())
            .optional()?;
        let different = if let Some(l) = live {
            let old: Value = serde_json::from_str(a[7].as_str().unwrap_or("{}"))?;
            let now: Value = serde_json::from_str(l[6].as_deref().unwrap_or("{}"))?;
            [1, 2, 3, 4, 5, 6, 8]
                .iter()
                .any(|&n| a[n].as_str() != l[n - 1].as_deref())
                || [
                    "title",
                    "artist",
                    "artists",
                    "album",
                    "albumArtist",
                    "albumId",
                    "isrc",
                    "duration",
                    "discNumber",
                    "trackNumber",
                    "cueRange",
                    "identityTags",
                ]
                .iter()
                .any(|k| !same(&old[k], &now[k]))
        } else {
            true
        };
        if different {
            touched.extend(affected);
        }
    }
    for (src, entities) in &owners {
        if !seen.contains(src) {
            touched.extend(entities.iter().cloned());
        }
    }
    // A removed/added artist credit can change a person's matching evidence independently of the track payload.
    let mut st=c.prepare("SELECT source_id,artist_id FROM catalog_source_artists WHERE artist_id IN (SELECT value FROM json_each(?))")?;
    let mut rows = st.query([serde_json::to_string(&reviewing)?])?;
    while let Some(r) = rows.next()? {
        let s: String = r.get(0)?;
        let artist: String = r.get(1)?;
        if !old_artists
            .get_mut(&s)
            .is_some_and(|set| set.remove(&artist))
        {
            touched.insert(artist);
        }
    }
    touched.extend(old_artists.into_values().flatten());
    for id in touched {
        c.execute("INSERT INTO metadata_identification_inputs VALUES(?,1) ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1",[id])?;
    }
    Ok(())
}
