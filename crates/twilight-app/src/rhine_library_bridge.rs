//! Native experience collection operations retain complete ordered occurrences.
use super::*;
use serde_json::{Value, json};
use twilight_core::playback::QueueEntryAction;
use twilight_core::twilight_db::{
    library::get_browse_revision,
    personal::list_playlists,
    playlist_lifecycle::{PlaylistMutation, mutate_playlist},
    playlist_view::{PlaylistQuery, open_playlist, read_playlist_rows},
    queue::{LibraryQueueSnapshot, read_queue_page},
};

#[derive(Default)]
pub(super) struct QueueState {
    library: std::sync::OnceLock<twilight_core::twilight_db::rhine_library::Reader>,
    queue: parking_lot::Mutex<Option<LibraryQueueSnapshot>>,
    playlists: parking_lot::Mutex<
        std::collections::HashMap<
            String,
            twilight_core::twilight_db::playlist_view::PlaylistSnapshot,
        >,
    >,
}

pub(super) fn append_snapshot(
    rt: &TwilightRuntime,
    playlist_id: &str,
    track: &Value,
) -> Result<(), String> {
    twilight_core::twilight_db::playlist_membership::append_snapshots(
        rt.app().db(),
        playlist_id,
        std::slice::from_ref(track),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn project_tracks(
    rt: &TwilightRuntime,
    state: &QueueState,
    saved: &mut Vec<Value>,
    tracks: Vec<Value>,
) -> Result<Vec<Value>, String> {
    let local_ids = tracks
        .iter()
        .filter(|t| {
            t["source"] == "local"
                && !t["albumId"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("album-") && id.len() == 70)
        })
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let revision = get_browse_revision(rt.app().db(), "library").map_err(|e| e.to_string())?;
    let bindings = state
        .library
        .get_or_init(|| {
            twilight_core::twilight_db::rhine_library::Reader::new(rt.app().db().clone())
        })
        .track_albums(&local_ids, revision)
        .map_err(|e| e.to_string())?;
    let favorites =
        twilight_core::twilight_db::music_search::favorite_states(rt.app().db(), &tracks)
            .map_err(|e| e.to_string())?;
    saved.extend(
        tracks
            .iter()
            .filter(|v| {
                v["source"]
                    .as_str()
                    .is_some_and(|s| !matches!(s, "" | "local" | "playlist-import"))
            })
            .cloned(),
    );
    Ok(tracks
        .into_iter()
        .zip(favorites)
        .map(|(track, favorite)| {
            let mut out = serde_json::Map::new();
            for key in [
                "id",
                "albumId",
                "title",
                "artist",
                "album",
                "duration",
                "format",
                "trackNumber",
                "discNumber",
                "sampleRate",
                "bitrate",
                "queueEntryId",
            ] {
                if let Some(value) = track.get(key) {
                    out.insert(key.into(), value.clone());
                }
            }
            out.insert(
                "bitsPerSample".into(),
                track
                    .get("bitDepth")
                    .or_else(|| track.get("bitsPerSample"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            out.insert("favorite".into(), favorite.into());
            if let Some(id) = track["id"].as_str().and_then(|id| bindings.get(id)) {
                out.insert("albumId".into(), id.clone().into());
            }
            out.insert("browserPlayable".into(), true.into());
            out.insert("audioUrl".into(), "".into());
            out.insert("relativePath".into(), "".into());
            Value::Object(out)
        })
        .collect())
}

pub(super) const METHODS: &[&str] = &[
    "library.list",
    "library.album",
    "library.search",
    "library.favorite",
    "library.addToPlaylist",
    "player.queue",
    "player.playQueue",
    "player.removeQueue",
    "player.reorderQueue",
    "player.clearQueue",
    "library.playlists",
    "library.deletePlaylist",
    "library.removeFromPlaylist",
    "library.createPlaylist",
];

fn album_dto(
    rt: &TwilightRuntime,
    state: &QueueState,
    saved: &mut Vec<Value>,
    album: twilight_core::twilight_db::rhine_library::Album,
) -> Result<Value, String> {
    let mut value = serde_json::to_value(album).map_err(|e| e.to_string())?;
    let tracks = value["tracks"].as_array().cloned().unwrap_or_default();
    value["tracks"] = Value::Array(project_tracks(rt, state, saved, tracks)?);
    if !value["coverUrl"]
        .as_str()
        .is_some_and(|s| s.starts_with("cover://") || s.starts_with("data:image/"))
    {
        value.as_object_mut().unwrap().remove("coverUrl");
    }
    Ok(value)
}

fn current(rt: &TwilightRuntime) -> Result<LibraryQueueSnapshot, String> {
    rt.app()
        .playback()
        .snapshot()
        .window
        .map(|w| w.queue)
        .ok_or_else(|| "Queue entry unavailable".into())
}
fn displayed(rt: &TwilightRuntime, state: &QueueState) -> Result<LibraryQueueSnapshot, String> {
    let now = current(rt)?;
    let shown = state.queue.lock().clone().unwrap_or_else(|| now.clone());
    if shown.id != now.id || shown.revision != now.revision {
        return Err("播放队列已变化，请刷新后重试".into());
    }
    Ok(shown)
}
fn index(args: &Value, key: &str, total: usize) -> Result<usize, String> {
    let value = args[key]
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "Value outside supported range".to_string())?;
    if total == 0 {
        return Err("Queue entry unavailable".into());
    }
    if !(0.0..=(total - 1) as f64).contains(&value) {
        return Err("Value outside supported range".into());
    }
    Ok(value.floor() as usize)
}

#[cfg(test)]
mod tests {
    use super::index;
    use serde_json::json;

    #[test]
    fn queue_positions_reject_outside_values_instead_of_selecting_another_row() {
        for value in [json!(-1), json!(3), json!("1"), json!(null)] {
            assert!(index(&json!({"index": value}), "index", 3).is_err());
        }
        assert!(index(&json!({"index": 0}), "index", 0).is_err());
        assert_eq!(index(&json!({"index": 1.9}), "index", 3).unwrap(), 1);
        assert_eq!(index(&json!({"index": 2}), "index", 3).unwrap(), 2);
    }
}
fn entry(rt: &TwilightRuntime, q: &LibraryQueueSnapshot, index: usize) -> Result<String, String> {
    let page = read_queue_page(rt.app().db(), &q.id, index, 1).map_err(|e| e.to_string())?;
    if page.queue.revision != q.revision {
        return Err("播放队列已变化，请刷新后重试".into());
    }
    page.items
        .first()
        .map(|e| e.entry_id.clone())
        .ok_or_else(|| "Queue entry unavailable".into())
}
pub(super) fn dispatch(
    rt: &TwilightRuntime,
    state: &QueueState,
    method: &str,
    args: &Value,
    saved: &mut Vec<Value>,
) -> Option<Result<Value, String>> {
    if !METHODS.contains(&method) {
        return None;
    }
    Some((|| match method {
        "library.favorite" | "library.addToPlaylist" => {
            let db = rt.app().db();
            let id = args["id"].as_str().ok_or("Missing track id")?;
            let revision = get_browse_revision(db, "library").map_err(|e| e.to_string())?;
            let record = twilight_core::twilight_db::library::get_track_by_id(db, id)
                .map_err(|e| e.to_string())?
                .ok_or("Track no longer available")?;
            let track = db
                .read(|conn| twilight_core::twilight_db::music_search::track_data(conn, &record))
                .map_err(|e| e.to_string())?;
            if method == "library.addToPlaylist" {
                append_snapshot(
                    rt,
                    args["playlistId"].as_str().ok_or("Playlist unavailable")?,
                    &track,
                )?;
                return Ok(Value::Null);
            }
            let liked = twilight_core::twilight_db::music_search::favorite_states(
                db,
                std::slice::from_ref(&track),
            )
            .map_err(|e| e.to_string())?[0];
            let stamp = db
                .read(|conn| twilight_core::twilight_db::music_search::read_versions(conn))
                .map_err(|e| e.to_string())?
                .0;
            twilight_core::twilight_db::music_search::set_favorites(
                db,
                std::slice::from_ref(&track),
                revision,
                &stamp,
                !liked,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .map_err(|e| e.to_string())?;
            let mut tracks = project_tracks(rt, state, saved, vec![track])?;
            Ok(tracks.remove(0))
        }
        "library.list" | "library.album" | "library.search" => {
            let reader = state.library.get_or_init(|| {
                twilight_core::twilight_db::rhine_library::Reader::new(rt.app().db().clone())
            });
            if method == "library.album" {
                let id = args["id"].as_str().ok_or("Album no longer available")?;
                let album = reader
                    .album(id)
                    .map_err(|e| e.to_string())?
                    .ok_or("Album no longer available")?;
                return album_dto(rt, state, saved, album);
            }
            if method == "library.list" {
                let offset =
                    super::rhine_controller::bounded_page(args, "offset", 0., 0., 10_000_000.)?;
                let limit = super::rhine_controller::bounded_page(args, "limit", 200., 1., 500.)?;
                let page = reader.list(offset, limit).map_err(|e| e.to_string())?;
                let albums = page
                    .albums
                    .into_iter()
                    .map(|a| album_dto(rt, state, saved, a))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(json!({"albums":albums,"total":page.total}));
            }
            let query = args["query"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect::<String>();
            let albums = reader.search_albums(&query).map_err(|e| e.to_string())?;
            let (revision, tracks) = reader.search_tracks(&query).map_err(|e| e.to_string())?;
            if revision != albums.revision {
                return Err("曲库在搜索期间发生变化，请重试".into());
            }
            let tracks = project_tracks(rt, state, saved, tracks)?;
            let albums = albums
                .albums
                .into_iter()
                .map(|a| album_dto(rt, state, saved, a))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"albums":albums,"tracks":tracks}))
        }
        "player.queue" => {
            let Some(w) = rt.app().playback().snapshot().window else {
                *state.queue.lock() = None;
                return Ok(json!([]));
            };
            let q = w.queue;
            if q.total > 10_000 {
                return Err("体验界面仅支持读取最多 10,000 首的队列".into());
            }
            let mut tracks = Vec::with_capacity(q.total);
            for offset in (0..q.total).step_by(200) {
                let page = read_queue_page(rt.app().db(), &q.id, offset, 200)
                    .map_err(|e| e.to_string())?;
                if page.queue.revision != q.revision {
                    return Err("播放队列已变化，请刷新后重试".into());
                }
                for item in page.items {
                    if item.track.is_none()
                        && item
                            .snapshot_json
                            .as_deref()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .is_none_or(|v| !v.is_object())
                    {
                        return Err("队列曲目已不可用，请刷新后重试".into());
                    }
                    let mut wire = rt
                        .app()
                        .db()
                        .read(|conn| {
                            twilight_core::twilight_db::queue_playlist::snapshot(conn, &item)
                        })
                        .map_err(|e| e.to_string())?;
                    wire["queueEntryId"] = item.entry_id.into();
                    tracks.push(wire);
                }
            }
            let now = current(rt)?;
            if tracks.len() != q.total || now.id != q.id || now.revision != q.revision {
                return Err("播放队列已变化，请刷新后重试".into());
            }
            *state.queue.lock() = Some(q);
            Ok(Value::Array(project_tracks(rt, state, saved, tracks)?))
        }
        "player.clearQueue" => {
            let q = displayed(rt, state)?;
            rt.app()
                .playback()
                .clear_queue_fenced(&q.id, q.revision)
                .map_err(|e| e.to_string())?;
            *state.queue.lock() = Some(q);
            Ok(Value::Null)
        }
        "player.playQueue" | "player.removeQueue" | "player.reorderQueue" => {
            let q = displayed(rt, state)?;
            let (id, action) = if method == "player.reorderQueue" {
                let from = index(args, "from", q.total)?;
                let to = index(args, "to", q.total)?;
                if from == to {
                    return Ok(Value::Null);
                }
                let anchor = if to < from { to } else { to + 1 };
                (
                    entry(rt, &q, from)?,
                    QueueEntryAction::MoveBefore(if anchor < q.total {
                        Some(entry(rt, &q, anchor)?)
                    } else {
                        None
                    }),
                )
            } else {
                let id = if let Some(id) = args["entryId"].as_str() {
                    id.to_owned()
                } else if method == "player.removeQueue" {
                    entry(rt, &q, index(args, "index", q.total)?)?
                } else {
                    return Err("Queue entry unavailable".into());
                };
                (
                    id,
                    if method == "player.playQueue" {
                        QueueEntryAction::Play
                    } else {
                        QueueEntryAction::Remove
                    },
                )
            };
            let result = rt
                .app()
                .playback()
                .edit_queue_entry(&q.id, q.revision, &id, action)
                .map_err(|e| e.to_string())?;
            *state.queue.lock() = Some(q);
            if method == "player.playQueue" {
                Ok(super::wallpaper_movie::webview_experience::build_player_state_dto(rt, &result))
            } else {
                Ok(Value::Null)
            }
        }
        "library.playlists" => {
            let db = rt.app().db();
            let revision = get_browse_revision(db, "playlists").map_err(|e| e.to_string())?;
            let mut output = Vec::new();
            let mut snapshots = std::collections::HashMap::new();
            for p in list_playlists(db)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|p| p.kind != "aggregate")
            {
                let view = open_playlist(db, &p.id, &PlaylistQuery::default())
                    .map_err(|e| e.to_string())?;
                let mut tracks = Vec::with_capacity(view.entry_ids.len());
                for offset in (0..view.entry_ids.len()).step_by(200) {
                    for (_, row) in read_playlist_rows(
                        db,
                        &view,
                        offset..(offset + 200).min(view.entry_ids.len()),
                    )
                    .map_err(|e| e.to_string())?
                    {
                        let wire = if let Some(track) = &row.track {
                            db.read(|conn| {
                                twilight_core::twilight_db::music_search::track_data(conn, track)
                            })
                            .map_err(|e| e.to_string())?
                        } else {
                            twilight_core::twilight_db::playlist_view::snapshot_metadata(&row)
                                .map_err(|e| e.to_string())?
                        };
                        if !wire["id"].is_string() {
                            continue;
                        }
                        tracks.push(wire);
                    }
                }
                snapshots.insert(p.id.clone(), view);
                output.push(json!({"id":p.id,"name":p.name,"isDefault":p.is_favorites_backing,"tracks":project_tracks(rt,state,saved,tracks)?}));
            }
            if get_browse_revision(db, "playlists").map_err(|e| e.to_string())? != revision {
                return Err("歌单已变化，请刷新后重试".into());
            }
            *state.playlists.lock() = snapshots;
            Ok(Value::Array(output))
        }
        "library.createPlaylist" => {
            let name = args["name"].as_str().ok_or("Invalid playlist name")?;
            let (id, _) = twilight_core::twilight_db::personal::append_tracks_to_manual_playlist(
                rt.app().db(),
                None,
                name,
                &[],
            )
            .map_err(|e| e.to_string())?;
            Ok(id.into())
        }
        "library.removeFromPlaylist" => {
            let id = args["playlistId"].as_str().ok_or("Playlist unavailable")?;
            let track_id = args["id"].as_str().ok_or("Missing track id")?;
            let view = state
                .playlists
                .lock()
                .get(id)
                .cloned()
                .ok_or("歌单已变化，请刷新后重试")?;
            let db = rt.app().db();
            if view.playlist.kind == "imported" {
                twilight_core::twilight_db::queue_external_playlist::remove_track(
                    db, &view, track_id,
                )
                .map_err(|e| e.to_string())?;
                return Ok(Value::Null);
            }
            for offset in (0..view.entry_ids.len()).step_by(200) {
                let rows =
                    read_playlist_rows(db, &view, offset..(offset + 200).min(view.entry_ids.len()))
                        .map_err(|e| e.to_string())?;
                if let Some((index, _)) = rows.iter().find(|(_, r)| r.item.track_id == track_id) {
                    let members = twilight_core::twilight_db::manual_members::Members::capture(
                        db,
                        &view,
                        *index,
                        &[],
                    )
                    .map_err(|e| e.to_string())?;
                    members
                        .edit(db, twilight_core::twilight_db::manual_members::Edit::Remove)
                        .map_err(|e| e.to_string())?;
                    return Ok(Value::Null);
                }
            }
            Err("曲目已不在当前歌单中".into())
        }
        "library.deletePlaylist" => {
            let id = args["id"].as_str().ok_or("Playlist unavailable")?;
            mutate_playlist(
                rt.app().db(),
                &PlaylistMutation::Delete { id: id.into() },
                None,
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        _ => unreachable!(),
    })())
}
