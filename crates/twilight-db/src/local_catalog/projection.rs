//! Build only source-scoped facts, aliases and memberships; never overwrite personal data.
use super::{offline, scan_identity::sacd_slot};
use crate::{DbError, DbResult, collection_search::album_key};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use uuid::Uuid;
fn alias(tx: &Connection, ns: &str, key: &str) -> DbResult<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT entity_id FROM catalog_aliases WHERE namespace=?1 AND key=?2",
            params![ns, key],
            |r| r.get(0),
        )
        .optional()?)
}
fn entity(
    tx: &Transaction<'_>,
    ns: &str,
    key: &str,
    kind: &str,
    title: &str,
    artist: &str,
    retained: Option<&str>,
) -> DbResult<String> {
    let found = alias(tx, ns, key)?;
    if let (Some(existing), Some(retained)) = (&found, retained)
        && existing != retained
    {
        return Err(DbError::Sync(format!(
            "已有来源与 {kind} 别名冲突，未改动个人资料"
        )));
    }
    let id = if let Some(id) = found.as_deref().or(retained) {
        let changed=tx.execute("UPDATE catalog_entities SET title=?2,artist=?3 WHERE id=?1 AND kind=?4 AND identity='source'",params![id,title,artist,kind])?;
        if changed == 0 {
            return Err(DbError::Sync(format!(
                "无法解析已有 {kind} 实体，未重建身份"
            )));
        }
        id.to_owned()
    } else {
        let id = format!("music_{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO catalog_entities VALUES(?1,?2,?3,?4,'source')",
            params![id, kind, title, artist],
        )?;
        id
    };
    if found.is_none() {
        tx.execute(
            "INSERT INTO catalog_aliases VALUES(?1,?2,?3)",
            params![ns, key, id],
        )?;
    }
    Ok(id)
}
pub(super) fn project(
    tx: &Transaction<'_>,
    release: &str,
    title: &str,
    artist: &str,
    identity: &str,
) -> DbResult<()> {
    let id: Option<String> = tx
        .query_row(
            "SELECT project_id FROM catalog_release_projects WHERE release_id=?1",
            [release],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        if tx.execute(
            "UPDATE catalog_entities SET title=?2,artist=?3 WHERE id=?1 AND kind='album_project'",
            params![id, title, artist],
        )? == 0
        {
            return Err(DbError::Sync("原有专辑项目缺失".into()));
        }
    } else {
        let id = format!("music_{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO catalog_entities VALUES(?1,'album_project',?2,?3,?4)",
            params![id, title, artist, identity],
        )?;
        tx.execute(
            "INSERT INTO catalog_release_projects VALUES(?1,?2)",
            params![release, id],
        )?;
    }
    Ok(())
}
fn credits(track: &Value) -> Vec<Value> {
    // Structured provider IDs must stay attached to their names; unmatched positions are not identities.
    let structured: Vec<_> = track["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["name"].as_str().is_some_and(|n| !n.trim().is_empty()))
        .collect();
    let tags = &track["identityTags"];
    let mut file = Vec::new();
    if tags["version"] == 1 && tags["scope"] == "audio_file" {
        if let Some(a) = tags["ncm"]["artists"].as_array() {
            file.extend(
                a.iter()
                    .filter_map(|v| v["name"].as_str())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(|n| json!({"name":n})),
            );
        } else if tags["artists"]["origin"] == "audio_tag" {
            file.extend(
                tags["artists"]["value"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(|name| json!({"name":name.trim()})),
            );
        }
    }
    let mut seen = std::collections::HashSet::new();
    file.retain(|c| seen.insert(c["name"].as_str().unwrap_or("").to_owned()));
    let names = if !structured.is_empty()
        && (structured.len() > 1
            || structured[0].get("id").is_some()
            || !(file.len() == 1
                && file[0]["name"].as_str().map(str::trim)
                    == structured[0]["name"].as_str().map(str::trim)))
    {
        structured.into_iter().cloned().collect()
    } else if file.len() > 1
        || tags["ncm"]["artists"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    {
        file
    } else {
        let display = file
            .first()
            .and_then(|a| a["name"].as_str())
            .unwrap_or_else(|| track["artist"].as_str().unwrap_or(""));
        crate::identity::library_artist_credits(display)
            .into_iter()
            .map(|name| json!({"name":name}))
            .collect()
    };
    names
        .iter()
        .take(128)
        .filter_map(|a| {
            let name = a["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let mut credit = json!({"name":name});
            if a["id"].is_string() || a["id"].is_number() {
                credit["id"] = a["id"].clone()
            }
            Some(credit)
        })
        .collect()
}
fn snapshot(track: &Value, artists: &[Value]) -> Value {
    let mut value = json!({"id":track["id"],"title":track["title"],"artist":track["artist"],"album":track["album"],"source":"local",
        "duration":track["duration"],"size":track["size"],"filePath":"","fileName":"","cover":null,"lyrics":null});
    for key in [
        "albumId",
        "albumArtist",
        "releaseDate",
        "genre",
        "isrc",
        "format",
        "sampleRate",
        "bitDepth",
        "bitrate",
        "discNumber",
        "trackNumber",
        "ncmSongId",
        "addedAt",
    ] {
        if track[key].is_string() || track[key].is_number() {
            value[key] = track[key].clone();
        }
    }
    if track["cueRange"].is_object() {
        let mut cue = json!({});
        for k in [
            "startSeconds",
            "endSeconds",
            "pregapSeconds",
            "virtualPregapSeconds",
            "sourcePregapSeconds",
        ] {
            if track["cueRange"][k].is_number() {
                cue[k] = track["cueRange"][k].clone();
            }
        }
        value["cueRange"] = cue;
    }
    if !artists.is_empty() {
        value["artists"] = json!(artists);
    }
    value
}

pub(super) fn publish(tx: &Transaction<'_>, track: &Value, key: &str, now: i64) -> DbResult<bool> {
    let text = |key: &str| track[key].as_str().unwrap_or("");
    let id = text("id");
    let title = text("title");
    let artist = text("artist");
    let album = text("album");
    let album_key = json!(["album", "local", album_key(track)]).to_string();
    let artists = credits(track);
    let mut view = snapshot(track, &artists);
    let old_payload: Option<String> = tx
        .query_row(
            "SELECT payload FROM catalog_sources WHERE source_key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(old) = old_payload {
        let old: Value = serde_json::from_str(&old)?;
        if old.get("identityTags").is_some() {
            view["identityTags"] = old["identityTags"].clone();
        }
        if view==old && tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_sources s
            JOIN catalog_memberships m ON m.source_id=s.id AND m.owner='local'
            JOIN catalog_aliases r ON r.namespace='source.recording' AND r.key=s.source_key AND r.entity_id=s.recording_id
            WHERE s.source_key=?1 AND s.track_id=?2 AND s.availability='indexed' AND
            ((?3 AND s.release_id IS NULL) OR (s.album_key=?4 AND EXISTS(SELECT 1 FROM catalog_release_projects p WHERE p.release_id=s.release_id)))
            AND NOT EXISTS(SELECT 1 FROM catalog_pending WHERE track_id=s.track_id))",params![key,id,album.trim().is_empty(),album_key],|r|r.get::<_,bool>(0))?{
            return Ok(false)
        }
    }
    let mut previous: Option<(String, String, Option<String>)> = tx
        .query_row(
            "SELECT id,recording_id,release_id FROM catalog_sources WHERE source_key=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if previous.is_none() && (track["cueRange"].is_object() || track["subTrack"].is_string()) {
        previous = adopt_partial_favorite(tx, id, key)?;
    }
    let recording = entity(
        tx,
        "source.recording",
        key,
        "recording",
        title,
        artist,
        previous.as_ref().map(|v| v.1.as_str()),
    )?;
    let release = if !album.trim().is_empty() {
        let owner = if text("albumArtist").is_empty() {
            artist
        } else {
            text("albumArtist")
        };
        let old = if text("albumId").trim().is_empty()
            && alias(tx, "source.release", &album_key)?.is_none()
        {
            previous.as_ref().and_then(|v| v.2.as_deref())
        } else {
            None
        };
        let release = entity(
            tx,
            "source.release",
            &album_key,
            "release",
            album,
            owner,
            old,
        )?;
        project(tx, &release, album, owner, "source")?;
        Some(release)
    } else {
        None
    };
    let payload = view.to_string();
    offline(tx, id, Some(key))?;
    let source = if let Some((source, _, _)) = previous {
        tx.execute("UPDATE catalog_sources SET track_id=?1,release_id=?2,album_key=?3,payload=?4,availability='indexed' WHERE id=?5",
            params![id,release,release.as_ref().map(|_|&album_key),payload,source])?;
        source
    } else {
        let source = format!("source_{}", Uuid::new_v4());
        tx.execute(
            "INSERT INTO catalog_sources VALUES(?1,?2,'local',?3,?4,?5,?6,?7,'indexed')",
            params![
                source,
                key,
                id,
                recording,
                release,
                release.as_ref().map(|_| &album_key),
                payload
            ],
        )?;
        source
    };
    tx.execute("DELETE FROM catalog_facts WHERE source_id=?1", [&source])?;
    let fact = |entity: &str, field: &str, value: &str| -> DbResult<()> {
        if !value.trim().is_empty() {
            tx.execute(
                "INSERT OR REPLACE INTO catalog_facts VALUES(?1,?2,?3,?4,'file')",
                params![source, entity, field, value],
            )?;
        }
        Ok(())
    };
    fact(&recording, "title", title)?;
    fact(&recording, "artist", artist)?;
    if let Some(r) = &release {
        fact(r, "album", album)?;
    }
    let mut performers = Vec::new();
    for (i, a) in artists.iter().enumerate() {
        let name = a["name"].as_str().unwrap();
        let key = if let Some(id) = a.get("id") {
            json!([
                "local",
                id.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| id.to_string())
            ])
        } else {
            json!(["local", recording, "name", name])
        }
        .to_string();
        let old = if a.get("id").is_none() && alias(tx, "source.artist", &key)?.is_none() {
            tx.query_row("SELECT e.id FROM catalog_entities e JOIN catalog_aliases a ON a.entity_id=e.id WHERE a.namespace='source.artist' AND a.key=?1 AND trim(e.title)=?2",params![json!(["local",recording,i]).to_string(),name],|r|r.get::<_,String>(0)).optional()?
        } else {
            None
        };
        let performer = entity(
            tx,
            "source.artist",
            &key,
            "artist",
            name,
            "",
            old.as_deref(),
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO catalog_source_artists VALUES(?1,?2)",
            params![source, performer],
        )?;
        fact(&performer, "artist", name)?;
        performers.push(performer);
    }
    tx.execute("DELETE FROM catalog_source_artists WHERE source_id=?1 AND artist_id NOT IN(SELECT value FROM json_each(?2))",params![source,json!(performers).to_string()])?;
    tx.execute("INSERT OR IGNORE INTO catalog_state VALUES('membership_added:'||?1,CASE WHEN EXISTS(SELECT 1 FROM catalog_memberships WHERE source_id=?1) THEN 'unknown' ELSE ?2 END)",params![source,now.to_string()])?;
    tx.execute(
        "INSERT OR IGNORE INTO catalog_memberships VALUES('local',?1)",
        [&source],
    )?;
    tx.execute("DELETE FROM catalog_pending WHERE track_id=?1", [id])?;
    Ok(true)
}

/// The v8 native favorites helper retained CUE keys with only the endpoints. Upgrade
/// that exact provisional recording; a complete or imported selector remains independent.
fn adopt_partial_favorite(
    tx: &Transaction<'_>,
    id: &str,
    key: &str,
) -> DbResult<Option<(String, String, Option<String>)>> {
    let full: Value = serde_json::from_str(key)?;
    let mut st=tx.prepare("SELECT s.id,s.source_key,s.recording_id FROM catalog_sources s
      WHERE s.provider='local' AND s.track_id=?1 AND s.release_id IS NULL AND s.availability='unknown'
      AND NOT EXISTS(SELECT 1 FROM catalog_memberships WHERE source_id=s.id)
      AND NOT EXISTS(SELECT 1 FROM catalog_import_rows WHERE table_name='catalog_sources' AND row_key=json_array(s.id))")?;
    let rows = st.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut matched = None;
    for row in rows {
        let (source, raw, recording) = row?;
        let previous: Value = serde_json::from_str(&raw)?;
        let range = &previous[3];
        if previous[0] != full[0] || previous[1] != full[1] {
            continue;
        }
        let old_sacd = previous[2]
            .as_str()
            .filter(|s| !s.contains('?'))
            .and_then(sacd_slot);
        let same_sacd = old_sacd.is_some()
            && old_sacd == full[2].as_str().and_then(sacd_slot)
            && previous[3].is_null()
            && full[3].is_null();
        let same_cue = previous[2] == full[2]
            && range.is_object()
            && full[3].is_object()
            && range["startSeconds"].is_number()
            && range["endSeconds"].is_number()
            && !range
                .as_object()
                .unwrap()
                .iter()
                .any(|(k, v)| v.as_f64() != full[3][k].as_f64());
        if !same_cue && !same_sacd {
            continue;
        }
        if matched.is_some() {
            return Err(DbError::Sync(
                "多个已有收藏录音与该选择器相符，未合并".into(),
            ));
        }
        matched = Some((source, recording, None));
    }
    drop(st);
    if let Some((s, _, _)) = &matched {
        tx.execute(
            "UPDATE catalog_sources SET source_key=?1 WHERE id=?2",
            params![key, s],
        )?;
    }
    Ok(matched)
}
