//! Rebuild the matcher's source fence from the *current* indexed observations, not from a candidate.
//! Source snapshots already contain the original catalog's normalized identityTags. Descriptive
//! fields (cover, lyrics, etc.) do not participate. JS measures JSON in UTF-16 code units.
use super::*;
use serde_json::json;
use std::collections::BTreeMap;
pub(super) fn active(c: &Connection, id: &str, history: bool) -> DbResult<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=?1 AND s.availability<>'missing' AND (?2=0 OR EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id) AND (s.provider<>'local' OR EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id))))",params![id,history],|r|r.get(0))?)
}
fn legacy(t: &Value) -> Value {
    let mut v =
        json!({"version":1,"scope":if t["cueRange"].is_object(){"cue_track"}else{"audio_file"}});
    for k in ["title", "artist", "album", "albumArtist"] {
        if t[k].as_str().is_some_and(|s| !s.is_empty()) {
            v[k] = json!({"value":t[k],"origin":"legacy"})
        }
    }
    for (k, to) in [
        ("duration", "durationSeconds"),
        ("trackNumber", "trackNumber"),
        ("discNumber", "discNumber"),
    ] {
        if t[k].as_f64().is_some_and(|n| n > 0.) {
            v[to] = json!({"value":t[k],"origin":"legacy"})
        }
    }
    v
}
fn js_number(n: &serde_json::Number) -> String {
    let s = n.as_f64().unwrap_or(0.).to_string();
    if s == "-0" {
        return "0".into();
    }
    let v = n.as_f64().unwrap_or(0.).abs();
    if v != 0. && !(1e-6..1e21).contains(&v) {
        let exp = format!("{:e}", n.as_f64().unwrap_or(0.));
        let (mant, e) = exp.split_once('e').unwrap();
        return format!("{mant}e{:+}", e.parse::<i32>().unwrap());
    }
    s
}
fn units(v: &Value) -> usize {
    let list = |len: usize, sum: usize| 2 + len.saturating_sub(1) + sum;
    match v {
        Value::Array(a) => list(a.len(), a.iter().map(units).sum()),
        Value::Object(o) => list(
            o.len(),
            o.iter()
                .map(|(k, v)| {
                    serde_json::to_string(k).unwrap().encode_utf16().count() + 1 + units(v)
                })
                .sum(),
        ),
        Value::Number(n) => js_number(n).len(),
        _ => v.to_string().encode_utf16().count(),
    }
}
fn trim_js(s: &str) -> &str {
    s.trim_matches(|c: char| c == '\u{feff}' || c != '\u{85}' && c.is_whitespace())
}
struct TagText {
    left: usize,
    truncated: bool,
    extra: usize,
}
impl TagText {
    fn text(&mut self, v: &Value) -> Option<String> {
        let s = v.as_str()?;
        let trimmed = trim_js(s);
        if trimmed.is_empty() {
            return None;
        }
        let limit = self.left.min(2048);
        self.truncated |= s.encode_utf16().count() > limit;
        let mut result = String::new();
        let mut used = 0;
        for c in trimmed.chars() {
            if used == limit {
                break;
            }
            if c.len_utf16() + used > limit {
                result.push('\u{fffd}');
                self.extra += 5;
                used += 1;
                break;
            }
            result.push(c);
            used += c.len_utf16();
        }
        self.left -= used;
        (!result.is_empty()).then_some(result)
    }
    fn list(&mut self, v: &Value) -> Vec<String> {
        let Some(a) = v.as_array() else { return vec![] };
        self.truncated |= a.len() > 64;
        a.iter().take(64).filter_map(|v| self.text(v)).collect()
    }
}
fn normalized_tags(v: &Value) -> Option<(Value, usize)> {
    if v["version"] != 1 || !matches!(v["scope"].as_str(), Some("cue_track" | "audio_file")) {
        return None;
    }
    let mut out = json!({"version":1,"scope":v["scope"]});
    let mut text = TagText {
        left: 16384,
        truncated: v["truncated"] == true,
        extra: 0,
    };
    let n = &v["ncm"];
    let num = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty()
                && !s.starts_with('0')
                && s.len() <= 16
                && s.bytes().all(|b| b.is_ascii_digit())
        })
    };
    let name = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !trim_js(s).is_empty() && !s.contains('\0') && s.encode_utf16().count() <= 2048
        })
    };
    if num(&n["recordingId"])
        && num(&n["releaseId"])
        && name(&n["title"])
        && name(&n["album"])
        && n["durationSeconds"].as_f64().is_some_and(|n| n > 0.)
        && let Some(a) = n["artists"].as_array()
        && !a.is_empty()
        && a.len() <= 64
        && a.iter().all(|p| num(&p["id"]) && name(&p["name"]))
        && units(n) <= 16384
    {
        out["ncm"] = json!({"recordingId":n["recordingId"],"releaseId":n["releaseId"],"title":n["title"],"album":n["album"],"durationSeconds":n["durationSeconds"],"artists":a.iter().map(|a|json!({"id":a["id"],"name":a["name"]})).collect::<Vec<_>>()});
    }
    let apple = &v["apple"];
    if num(&apple["recordingId"]) && num(&apple["releaseId"]) {
        let mut ids = json!({
            "recordingId": apple["recordingId"],
            "releaseId": apple["releaseId"]
        });
        for key in ["artistId", "storefrontId"] {
            if num(&apple[key]) {
                ids[key] = apple[key].clone();
            }
        }
        out["apple"] = ids;
    }
    for k in [
        "title",
        "artist",
        "artists",
        "album",
        "albumArtist",
        "albumArtists",
        "genres",
        "durationSeconds",
        "trackNumber",
        "trackTotal",
        "discNumber",
        "discTotal",
    ] {
        let f = &v[k];
        if !matches!(
            f["origin"].as_str(),
            Some("audio_tag" | "cue" | "filename" | "manual" | "legacy")
        ) {
            continue;
        }
        let v = &f["value"];
        let field = match k {
            "artists" | "albumArtists" | "genres" => {
                let l = text.list(v);
                (!l.is_empty()).then(|| json!(l))
            }
            "title" | "artist" | "album" | "albumArtist" => text.text(v).map(Value::String),
            _ => v
                .as_f64()
                .filter(|n| {
                    *n > 0.
                        && (k == "durationSeconds"
                            || n.fract() == 0. && *n <= 9_007_199_254_740_991.)
                })
                .map(|_| v.clone()),
        };
        if let Some(value) = field {
            out[k] = json!({"value":value,"origin":f["origin"]});
        }
    }
    if v["musicbrainz"].is_object() || v["musicbrainz"].is_array() {
        let m = &v["musicbrainz"];
        let mut mb = json!({"artistIds":text.list(&m["artistIds"]),"albumArtistIds":text.list(&m["albumArtistIds"])});
        for k in [
            "recordingId",
            "releaseTrackId",
            "releaseId",
            "releaseGroupId",
        ] {
            if let Some(s) = text.text(&m[k]) {
                mb[k] = json!(s)
            }
        }
        out["musicbrainz"] = mb;
    }
    out["isrcs"] = json!(text.list(&v["isrcs"]));
    if let Some(s) = text.text(&v["barcode"]) {
        out["barcode"] = json!(s)
    }
    out["catalogNumbers"] = json!(text.list(&v["catalogNumbers"]));
    if text.truncated {
        out["truncated"] = json!(true)
    }
    Some((out, text.extra))
}
pub(super) fn artist_indexes(
    c: &Connection,
    id: &str,
    p: &str,
    rec: &str,
    artists: &[Value],
) -> DbResult<Vec<usize>> {
    let mut out = Vec::new();
    let mut sql=c.prepare_cached("SELECT a.entity_id,e.title FROM catalog_aliases a JOIN catalog_entities e ON e.id=a.entity_id WHERE namespace='source.artist' AND key=?")?;
    for (i, a) in artists.iter().enumerate() {
        let name = a["name"].as_str().unwrap_or("").trim();
        let key = if let Some(v) = a.get("id") {
            json!([
                p,
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| if let Value::Number(n) = v {
                        js_number(n)
                    } else {
                        v.to_string()
                    })
            ])
        } else {
            json!([p, rec, "name", name])
        };
        let mut find = |key: Value| -> DbResult<Option<(String, String)>> {
            Ok(sql
                .query_row([key.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?)
        };
        let current = match find(key)? {
            Some(v) => Some(v),
            None if a.get("id").is_none() => {
                find(json!([p, rec, i]))?.filter(|(_, t)| t.trim() == name)
            }
            None => None,
        };
        if current.is_some_and(|(owner, _)| owner == id) {
            out.push(i)
        }
    }
    Ok(out)
}
pub(super) fn version(c: &Connection, id: &str) -> DbResult<String> {
    let(rev,kind,title,artist):(i64,String,String,String)=c.query_row("SELECT coalesce(i.revision,0),e.kind,e.title,e.artist FROM catalog_entities e LEFT JOIN metadata_identification_inputs i ON i.entity_id=e.id WHERE e.id=?",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    let mut st=c.prepare_cached("SELECT id,provider,track_id,source_key,recording_id,payload FROM catalog_sources WHERE id IN (SELECT DISTINCT b.source_id FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=? AND s.availability<>'missing' ORDER BY b.source_id LIMIT 64) ORDER BY id")?;
    let mut rows = st.query([id])?;
    let mut ids = Vec::new();
    let mut len = 0;
    let mut cohorts = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let sid: String = r.get(0)?;
        let p: String = r.get(1)?;
        let t: Value = serde_json::from_str(&r.get::<_, String>(5)?)?;
        let artists = t["artists"]
            .as_array()
            .filter(|a| !a.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                vec![if let Some(v) = t.get("artist") {
                    json!({"name":v})
                } else {
                    json!({})
                }]
            });
        let ix = if kind == "artist" {
            artist_indexes(c, id, &p, &r.get::<_, String>(4)?, &artists)?
        } else {
            vec![]
        };
        let mut item = json!({"sourceId":sid,"provider":p,"trackId":r.get::<_,String>(2)?,"albumArtist":t["albumArtist"].as_str().unwrap_or(""),"artists":artists,"artistIndexes":ix});
        for k in [
            "title",
            "artist",
            "album",
            "albumId",
            "duration",
            "discNumber",
            "trackNumber",
            "isrc",
        ] {
            if let Some(v) = t.get(k) {
                item[k] = v.clone()
            }
        }
        let (tags, split) = normalized_tags(&t["identityTags"]).unwrap_or_else(|| (legacy(&t), 0));
        item["tags"] = tags;
        if p == "local" {
            let key: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
            if key[0] == "local"
                && let Some(path) = key[1].as_str()
            {
                let mut normalized = String::new();
                for ch in path.chars() {
                    if matches!(ch, '/' | '\\') {
                        if !normalized.ends_with('\\') {
                            normalized.push('\\')
                        }
                    } else {
                        normalized.push(ch)
                    }
                }
                if let Some((dir, _)) = normalized.trim_end_matches('\\').rsplit_once('\\')
                    && !dir.is_empty()
                {
                    let n = cohorts.len() + 1;
                    item["albumCohort"] =
                        json!(cohorts.entry(dir.to_owned()).or_insert(n).to_string());
                }
            }
        }
        len += units(&item) + split;
        if len > 262144 {
            break;
        }
        ids.push(sid)
    }
    Ok(json!([rev, kind, title, artist, ids]).to_string())
}
pub(super) fn member_current(c: &Connection, a: &Value) -> DbResult<bool> {
    let proof = &a["evidence"]["verification"];
    if proof["method"] != "album_member" {
        return Ok(true);
    }
    let p = &proof["parent"];
    let Some(id) = p["entityId"].as_str() else {
        return Ok(false);
    };
    let stamp:Option<String>=c.query_row("SELECT json_extract(h.evidence,'$.inputVersion') FROM metadata_identity_history h JOIN metadata_identity_links l ON l.id=h.link_id JOIN catalog_entities e ON e.id=l.entity_id WHERE h.seq=?1 AND h.candidate_id=?2 AND h.state='confirmed' AND h.target_id=l.target_id AND l.entity_id=?3 AND l.state='confirmed' AND l.revision=?4 AND e.kind IN ('release','album_project') AND json_extract(h.evidence,'$.decision.mode')='automatic' AND json_extract(h.evidence,'$.decision.rule') IN ('album_tracks','platform_album_tracks')",params![p["historySeq"].as_i64(),p["candidateId"].as_str(),id,p["linkRevision"].as_i64()],|r|r.get(0)).optional()?.flatten();
    Ok(active(c, id, false)? && stamp == Some(version(c, id)?))
}
