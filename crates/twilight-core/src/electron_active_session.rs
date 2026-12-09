//! Adopt the active Electron queue only on the very first migration into an empty native profile.
use crate::{
    CoreError, CoreResult, PlaybackOrderMode, PlaybackResumeMode,
    playback::{
        LibraryPlaybackQueueReference, PlaybackSessionDocument, PlaybackWorkspacePersistence,
    },
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use twilight_db::{
    TwilightDb, queue,
    queue_workspace::{self, RestoredEntry},
};
struct Envelope {
    data: Value,
    revision: i64,
}
fn candidate(path: &Path, max: u64) -> Option<Envelope> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    use std::io::Read as _;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > max {
        return None;
    }
    let v: Value = serde_json::from_slice(&buf).ok()?;
    if v.get("data").is_some() && v.get("revision").is_some() {
        Some(Envelope {
            revision: v["revision"].as_i64()?,
            data: v["data"].clone(),
        })
    } else {
        Some(Envelope {
            revision: 0,
            data: v,
        })
    }
}
fn backup(p: &Path) -> PathBuf {
    let mut name = p.as_os_str().to_owned();
    name.push(".bak");
    name.into()
}
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.encode_utf16().count() <= 8192 && !s.contains('\0')
}
fn parse_mode(v: &Value) -> Option<PlaybackOrderMode> {
    Some(match v.as_str().unwrap_or("sequential") {
        "sequential" => PlaybackOrderMode::Sequential,
        "repeat" | "repeat_one" => PlaybackOrderMode::Repeat,
        "listLoop" | "loop" => PlaybackOrderMode::ListLoop,
        "shuffle" => PlaybackOrderMode::Shuffle,
        _ => return None,
    })
}
fn valid_session(v: &Value) -> bool {
    if v.is_null() {
        return true;
    }
    v["version"] == 1
        && matches!(v["mode"].as_str(), Some("track" | "trackAndPosition"))
        && v["track"]["id"].as_str().is_some_and(valid_id)
        && v["position"]
            .as_f64()
            .is_some_and(|n| n.is_finite() && n >= 0.)
        && v.get("queue").is_none_or(Value::is_array)
        && v.get("queueRevision").is_none_or(|r| r.as_u64().is_some())
        && v.get("libraryQueue").is_none_or(|r| {
            r["id"].as_str().is_some_and(valid_id)
                && r["entryId"].as_str().is_some_and(valid_id)
                && r["index"].as_u64().is_some()
                && r["revision"].as_u64().is_some()
                && v.get("queue").is_none()
                && v.get("queueRevision").is_none()
        })
}
pub(super) fn adopt(
    db: &TwilightDb,
    root: &Path,
    store: &PlaybackWorkspacePersistence,
    policy: PlaybackResumeMode,
) -> CoreResult<bool> {
    adopt_for(db, root, store, policy, crate::i18n::AppLocale::ZhCn)
}

pub(super) fn adopt_for(
    db: &TwilightDb,
    root: &Path,
    store: &PlaybackWorkspacePersistence,
    policy: PlaybackResumeMode,
    locale: crate::i18n::AppLocale,
) -> CoreResult<bool> {
    if policy == PlaybackResumeMode::Off {
        return Ok(false);
    }
    let p = root.join("playback-session.json");
    let Some(env) = [p.clone(), backup(&p)]
        .iter()
        .filter_map(|p| candidate(p, 2 * 1024 * 1024))
        .find(|e| valid_session(&e.data))
    else {
        return Ok(false);
    };
    let doc = &env.data;
    if doc.is_null()
        || doc["mode"] == "off"
        || doc["detachedHeartTrack"] == true
        || !doc["personalizedStream"].is_null()
    {
        return Ok(false);
    }
    let Some(mut mode) = parse_mode(&doc["playMode"]) else {
        return Ok(false);
    };
    let saved = doc["position"]
        .as_f64()
        .filter(|n| n.is_finite())
        .unwrap_or(0.)
        .max(0.);
    let mut pos =
        if policy == PlaybackResumeMode::TrackAndPosition && doc["mode"] == "trackAndPosition" {
            saved
        } else {
            0.
        };
    let (qid, index, entry, track, revision) = if !doc["libraryQueue"].is_null() {
        let Some(id) = doc["libraryQueue"]["id"].as_str().filter(|s| valid_id(s)) else {
            return Ok(false);
        };
        let Ok(q) = queue::get_queue_snapshot(db, id) else {
            return Ok(false);
        };
        if q.source_kind != "legacy" || q.state != "ready" || q.index < 0 {
            return Ok(false);
        }
        let Some(row) = queue::read_queue_page(db, id, q.index as usize, 1)?
            .items
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        if q.selected_entry_id.as_ref() != Some(&row.entry_id) {
            return Ok(false);
        }
        if let Some(m) = q.play_mode {
            mode = match m {
                queue::QueuePlayMode::Loop => PlaybackOrderMode::ListLoop,
                queue::QueuePlayMode::RepeatOne => PlaybackOrderMode::Repeat,
                queue::QueuePlayMode::Shuffle => PlaybackOrderMode::Shuffle,
                queue::QueuePlayMode::Sequential => PlaybackOrderMode::Sequential,
            };
        }
        (
            id.into(),
            row.position,
            row.entry_id,
            row.track_id,
            q.revision,
        )
    } else {
        let Some(source) = doc["track"]["id"].as_str().filter(|s| valid_id(s)) else {
            return Ok(false);
        };
        let qfile = root.join("playback-queue.json");
        let linked = doc["queueRevision"].as_i64().and_then(|revision| {
            [qfile.clone(), backup(&qfile)]
                .iter()
                .filter_map(|p| candidate(p, 32 * 1024 * 1024))
                .find(|e| e.revision == revision && e.data.is_array())
        });
        let tracks = doc["queue"]
            .as_array()
            .or_else(|| linked.as_ref().and_then(|q| q.data.as_array()))
            .filter(|a| !a.is_empty());
        let fallback = vec![doc["track"].clone()];
        let tracks = tracks.unwrap_or(&fallback);
        let mut rows = Vec::with_capacity(tracks.len());
        let mut seen = HashSet::new();
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        for (i, t) in tracks.iter().enumerate() {
            let Some(id) = t["id"].as_str().filter(|s| valid_id(s)) else {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "Electron 续播队列包含无标识的歌曲",
                    "Electron resume queue contains a track without an identifier",
                )));
            };
            let occ = by_id.entry(id).or_default();
            let base = t["queueEntryId"]
                .as_str()
                .map(str::trim)
                .filter(|s| valid_id(s))
                .map(str::to_owned)
                .unwrap_or_else(|| format!("queue:{id}:{occ}"));
            *occ += 1;
            let mut key = base.clone();
            let mut suffix = 1;
            while !seen.insert(key.clone()) {
                key = format!("{base}:{suffix}");
                suffix += 1;
            }
            // Compact original TrackData fields only. Account secrets and transport URLs
            // do not belong to the durable queue. Standard provider rows will use their
            // current registration; local entries retain explicit CUE/SACD routing.
            let mut o = serde_json::Map::new();
            for &field in &[
                "id",
                "title",
                "artist",
                "artists",
                "album",
                "albumId",
                "albumArtist",
                "duration",
                "size",
                "fileName",
                "format",
                "bpm",
                "streamQuality",
                "radioStationId",
                "podcastEpisodeId",
                "networkProfileId",
                "networkEntryId",
                "sampleRate",
                "bitrate",
                "bitDepth",
                "source",
                "sourceSelection",
                "ncmSongId",
                "providerMediaId",
                "providerAlbumId",
                "providerAlbumAudioId",
                "sourceTrackId",
                "ytmVideoId",
                "mediaPart",
                "subTrack",
                "cueRange",
                "cueSheetPath",
                "cueEncoding",
                "replayGainTrackGainDb",
                "replayGainAlbumGainDb",
                "replayGainTrackPeak",
                "replayGainAlbumPeak",
                "r128TrackGainDb",
                "r128AlbumGainDb",
            ] {
                if let Some(v) = t.get(field) {
                    o.insert(field.into(), v.clone());
                }
            }
            for k in ["cover", "coverSource"] {
                if let Some(c) = t[k].as_str().filter(|c| {
                    c.starts_with("cover://")
                        || c.starts_with("data:image/")
                        || Path::new(c).is_absolute()
                        || url::Url::parse(c).ok().is_some_and(|u| {
                            matches!(u.scheme(), "http" | "https")
                                && u.username().is_empty()
                                && u.password().is_none()
                                && u.query().is_none()
                        })
                }) {
                    o.insert(k.into(), Value::String(c.into()));
                }
            }
            if t["source"] == "network"
                && let Ok(mut entry) = serde_json::from_value::<twilight_network::NetworkEntry>(
                    t["networkSource"]["entry"].clone(),
                )
                && t["networkSource"]["profileId"].as_str() == Some(&entry.profile_id)
                && !entry.id.contains(['/', '\\', '?', '#'])
                && !entry.profile_id.contains(['/', '\\', '?', '#'])
            {
                entry.playback_url = None;
                o.insert(
                    "networkSource".into(),
                    serde_json::json!({"profileId":entry.profile_id,"entry":entry}),
                );
                o.insert(
                    "streamUrl".into(),
                    crate::hub::build_network_entry_uri(&entry.profile_id, &entry.id, false).into(),
                );
            }
            let local = t["source"].as_str().is_none_or(|s| s == "local");
            if local
                && let Some(path) = t["filePath"]
                    .as_str()
                    .filter(|p| Path::new(p).is_absolute())
            {
                o.insert("filePath".into(), Value::String(path.into()));
            } else if !local {
                o.insert("filePath".into(), Value::String(id.into()));
            }
            o.insert("queueEntryId".into(), key.clone().into());
            rows.push(RestoredEntry {
                entry_id: key,
                track_id: id.into(),
                original_position: i,
                snapshot: Value::Object(o),
            });
        }
        let occurrence = doc["track"]["queueEntryId"].as_str();
        let selected = occurrence
            .and_then(|k| {
                rows.iter()
                    .position(|r| r.entry_id == k && r.track_id == source)
            })
            .or_else(|| {
                doc["queueIndex"]
                    .as_u64()
                    .map(|i| i as usize)
                    .filter(|&i| rows.get(i).is_some_and(|r| r.track_id == source))
            })
            .or_else(|| rows.iter().position(|r| r.track_id == source))
            .unwrap_or(0);
        let row = &rows[selected];
        if row.track_id != source || occurrence.is_some_and(|k| k != row.entry_id) {
            pos = 0.;
        }
        if let Some(d) = row.snapshot["duration"].as_f64().filter(|d| *d > 0.) {
            pos = pos.min(d);
        }
        let key = row.entry_id.clone();
        let tid = row.track_id.clone();
        let wire = match mode {
            PlaybackOrderMode::ListLoop => "listLoop",
            PlaybackOrderMode::Repeat => "repeat",
            PlaybackOrderMode::Shuffle => "shuffle",
            _ => "sequential",
        };
        let id = queue_workspace::publish_electron_active(db, wire, &rows, selected)?;
        (id, selected, key, tid, 1)
    };
    store.save_session(&PlaybackSessionDocument {
        version: 1,
        saved_at: doc["savedAt"].as_str().unwrap_or_default().into(),
        mode: policy,
        play_mode: mode,
        track_id: track,
        position: pos,
        library_queue: Some(LibraryPlaybackQueueReference {
            id: qid,
            revision,
            entry_id: entry,
            index,
        }),
        unselected_queue_id: None,
        sleep_timer: doc
            .get("sleepTimer")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
    })?;
    Ok(true)
}
