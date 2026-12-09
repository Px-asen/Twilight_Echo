//! Browse handles preserve the query and occurrence the original remote actually clicked.
//! They describe a view, not an authenticated session or permission to a file.
use crate::{CoreError, CoreResult, PlaybackOrderMode, TwilightRuntime};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, atomic::AtomicBool},
};
use twilight_bridge::{PlayerRemoteCommand, RemoteBrowseRequest, RemoteBrowseView};
use twilight_db::{
    library::{LibraryPagedReader, remote_literal_window},
    personal::list_playlists,
    playlist_view::{
        PlaylistQuery, PlaylistSnapshot, open_playlist, read_playlist_rows, snapshot_metadata,
    },
    queue::{QueueInsertItem, QueueOrder},
};

#[derive(Clone)]
enum View {
    Library {
        recording: String,
        search: Arc<str>,
    },
    Playlist(String),
    Occurrence {
        playlist: Arc<str>,
        entry: String,
        search: Arc<str>,
        revision: i64,
        library: i64,
        metadata: i64,
        versions: Option<i64>,
    },
}
#[derive(Default)]
pub(super) struct Handles {
    order: VecDeque<String>,
    items: HashMap<String, View>,
}
/// The web protocol has no queue ID in its index commands. Give a replacement queue
/// a distinct wire revision even when both underlying queues happen to be on revision 1.
#[derive(Default)]
pub(super) struct WebQueueStamp {
    current: Option<(String, i64)>,
    wire: u64,
}
impl WebQueueStamp {
    pub(super) fn publish(&mut self, id: &str, revision: i64) -> u64 {
        if self
            .current
            .as_ref()
            .is_none_or(|(key, rev)| key != id || *rev != revision)
        {
            self.wire += 1;
            self.current = Some((id.to_owned(), revision));
        }
        self.wire
    }
    fn resolve(&self, wire: u64) -> CoreResult<(String, i64)> {
        self.current
            .clone()
            .filter(|_| wire == self.wire)
            .ok_or_else(|| CoreError::Conflict("queue_changed".into()))
    }
}
const PREFIX: &str = "remote-view:";
impl Handles {
    fn insert(&mut self, view: View) -> String {
        let key = format!("{PREFIX}{}", uuid::Uuid::new_v4());
        if self.order.len() >= 2048
            && let Some(old) = self.order.pop_front()
        {
            self.items.remove(&old);
        }
        self.order.push_back(key.clone());
        self.items.insert(key.clone(), view);
        key
    }
    pub(super) fn clear(&mut self) {
        self.order.clear();
        self.items.clear();
    }
}

fn checked_playlist(rt: &TwilightRuntime, id: &str, search: &str) -> CoreResult<PlaylistSnapshot> {
    open_playlist(
        rt.app().db(),
        id,
        &PlaylistQuery {
            search: search.into(),
            ..Default::default()
        },
    )
    .map_err(|e| match e {
        twilight_db::DbError::NotFound(_) => CoreError::NotFound("playlist_not_found".into()),
        other => other.into(),
    })
}
fn track(
    id: String,
    recording: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: f64,
) -> Value {
    json!({"id":id,"recordingId":recording,"title":title,"artist":artist,"album":album,"duration":duration})
}

impl TwilightRuntime {
    pub(super) fn remote_catalog(&self, req: &RemoteBrowseRequest) -> CoreResult<Value> {
        let db = self.app().db();
        let limit = req.limit.clamp(1, 100);
        let search: Arc<str> = req.query.trim().into();
        match req.view {
            RemoteBrowseView::Library => {
                let snapshot = remote_literal_window(db, &search, None)?;
                let page = LibraryPagedReader::default()
                    .hydrate_window(db, &snapshot, req.offset, limit)?;
                let mut handles = self.remote_views.lock();
                let items = page
                    .items
                    .into_iter()
                    .map(|t| {
                        let id = handles.insert(View::Library {
                            recording: t.id.clone(),
                            search: search.clone(),
                        });
                        track(id, &t.id, &t.title, &t.artist, &t.album, t.duration)
                    })
                    .collect::<Vec<_>>();
                Ok(
                    json!({"items":items,"offset":page.offset,"limit":limit,"total":page.total,"revision":page.library_revision,"libraryRevision":page.library_revision}),
                )
            }
            RemoteBrowseView::Playlists => {
                if let Some(key) = req.playlist_id.as_deref().filter(|s| !s.is_empty()) {
                    let playlist: Arc<str> = if key.starts_with(PREFIX) {
                        match self.remote_views.lock().items.get(key) {
                            Some(View::Playlist(id)) => id.as_str().into(),
                            _ => return Err(CoreError::NotFound("playlist_not_found".into())),
                        }
                    } else {
                        key.into()
                    };
                    let view = checked_playlist(self, &playlist, &search)?;
                    let total = view.entry_ids.len();
                    let start = req.offset.min(total);
                    let rows = read_playlist_rows(db, &view, start..(start + limit).min(total))?;
                    let mut items = Vec::with_capacity(rows.len());
                    let mut handles = self.remote_views.lock();
                    for (index, row) in rows {
                        let id = handles.insert(View::Occurrence {
                            playlist: playlist.clone(),
                            entry: view.entry_ids[index].clone(),
                            search: search.clone(),
                            revision: view.playlist.revision,
                            library: view.library_revision,
                            metadata: view.metadata_revision,
                            versions: view.aggregate.as_ref().map(|v| v.version.revision),
                        });
                        if let Some(t) = &row.track {
                            items.push(track(id, &t.id, &t.title, &t.artist, &t.album, t.duration))
                        } else {
                            let m = snapshot_metadata(&row)?;
                            items.push(track(
                                id,
                                &row.item.track_id,
                                m["title"].as_str().unwrap_or(&row.item.track_id),
                                m["artist"].as_str().unwrap_or(""),
                                m["album"].as_str().unwrap_or(""),
                                m["duration"].as_f64().unwrap_or(0.),
                            ));
                        }
                    }
                    Ok(
                        json!({"items":items,"offset":start,"limit":limit,"total":total,"playlistId":playlist.as_ref(),"revision":view.playlist.revision}),
                    )
                } else {
                    let mut lists = list_playlists(db)?;
                    let q = search.to_lowercase();
                    if !q.is_empty() {
                        lists.retain(|p| p.name.to_lowercase().contains(&q));
                    }
                    let total = lists.len();
                    let offset = req.offset.min(total);
                    let mut h = self.remote_views.lock();
                    let items=lists.into_iter().skip(offset).take(limit).map(|p|{let key=h.insert(View::Playlist(p.id.clone()));json!({"id":key,"playlistId":p.id,"title":p.name,"artist":"","album":"","duration":0,"trackCount":p.item_count.max(0)})}).collect::<Vec<_>>();
                    Ok(json!({"items":items,"offset":offset,"total":total,"limit":limit}))
                }
            }
            RemoteBrowseView::Queue => unreachable!(),
        }
    }
    pub(super) async fn web_remote_command(
        self: &Arc<Self>,
        cmd: PlayerRemoteCommand,
    ) -> CoreResult<()> {
        if let PlayerRemoteCommand::JumpQueue { index, revision }
        | PlayerRemoteCommand::RemoveQueue { index, revision } = &cmd
        {
            let (id, rev) = self.web_queue_stamp.lock().resolve(*revision)?;
            self.app().playback().apply_remote_queue_index(
                &id,
                rev,
                *index,
                matches!(cmd, PlayerRemoteCommand::RemoveQueue { .. }),
            )?;
            self.refresh_remote_snapshot().await;
            self.broadcast_core_state().await;
            return Ok(());
        }
        let (key, play) = match &cmd {
            PlayerRemoteCommand::PlayTrack { id } if id.starts_with(PREFIX) => (id, true),
            PlayerRemoteCommand::EnqueueTrack { id } if id.starts_with(PREFIX) => (id, false),
            _ => return self.execute_remote_command(cmd).await,
        };
        let token = self
            .remote_views
            .lock()
            .items
            .get(key)
            .cloned()
            .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
        let coord = self.app().playback();
        let mode = match coord.snapshot().play_mode {
            PlaybackOrderMode::Heart => PlaybackOrderMode::Sequential,
            m => m,
        };
        let db = self.app().db();
        match token {
            View::Playlist(_) => return Err(CoreError::NotFound("track_not_found".into())),
            View::Library { recording, search } => {
                if !play {
                    return self
                        .execute_remote_command(PlayerRemoteCommand::EnqueueTrack { id: recording })
                        .await;
                }
                let db = db.clone();
                let q = tokio::task::spawn_blocking(move || -> CoreResult<_> {
                    let snap = remote_literal_window(&db, &search, Some(&recording))?;
                    let index = snap
                        .anchor_index
                        .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                    let q = twilight_db::queue::create_remote_library_view_queue(
                        &db,
                        &snap,
                        index,
                        if mode == PlaybackOrderMode::Shuffle {
                            QueueOrder::Shuffle
                        } else {
                            QueueOrder::Original
                        },
                        crate::playback::to_queue_play_mode(mode),
                    )?;
                    Ok(q)
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
                coord.bind_queue(&q.id, mode, true, 0.)?;
            }
            View::Occurrence {
                playlist,
                entry,
                search,
                revision,
                library,
                metadata,
                versions,
            } => {
                let view = checked_playlist(self, &playlist, &search)?;
                if view.playlist.revision != revision
                    || view.library_revision != library
                    || view.metadata_revision != metadata
                    || view.aggregate.as_ref().map(|v| v.version.revision) != versions
                {
                    return Err(CoreError::Conflict("playlist_changed".into()));
                }
                let idx = view
                    .entry_ids
                    .iter()
                    .position(|e| e == &entry)
                    .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                if play {
                    self.play_saved_playlist(
                        Arc::new(view),
                        idx,
                        mode,
                        Arc::new(AtomicBool::new(false)),
                    )
                    .await?;
                } else {
                    let (_, row) = read_playlist_rows(db, &view, idx..idx + 1)?
                        .pop()
                        .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                    let item: QueueInsertItem = row.queue_item()?;
                    coord.enqueue_items(&[item], false)?;
                }
            }
        }
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(())
    }
}

/// Cache the one bounded raster currently displayed by the phone. Never expose the local URI,
/// absolute path, origin URL or a grant. Cache file reads and resampling stay off the UI thread.
#[derive(Default)]
pub(super) struct ArtworkPreview(tokio::sync::Mutex<Option<(String, Option<String>)>>);
impl ArtworkPreview {
    pub(super) async fn preview(
        &self,
        state: &crate::PlaybackCoordinatorState,
        rt: &TwilightRuntime,
    ) -> Option<String> {
        let cur = state.window.as_ref()?.current.as_ref()?;
        let meta = cur
            .snapshot_json
            .as_deref()
            .and_then(|j| serde_json::from_str::<Value>(j).ok())
            .unwrap_or_default();
        let mut reference = cur
            .track
            .as_ref()
            .and_then(|t| t.cover_ref.as_deref())
            .or_else(|| {
                ["coverDataUrl", "coverUrl", "cover"]
                    .iter()
                    .find_map(|k| meta[k].as_str())
            })?
            .to_owned();
        if reference.len() > 22 * 1024 * 1024 {
            return None;
        }
        if reference.starts_with("twilight-media://image/native-") {
            reference = rt
                .artwork()
                .observe(&reference, crate::ArtworkSize::Grid)?
                .to_string();
        }
        if !reference.starts_with("data:image/") && !reference.starts_with("cover://") {
            return None;
        }
        let mut mem = self.0.lock().await;
        if let Some((key, result)) = mem.as_ref()
            && key == &reference
        {
            return result.clone();
        }
        let paths = rt.app().paths();
        let mut roots = vec![paths.cover_cache_dir.clone()];
        if let Some(r) = &paths.legacy_userdata_dir {
            roots.extend([r.join("music-cache/cover-cache"), r.join("cover-cache")]);
        }
        let lookup = reference.clone();
        let result = tokio::task::spawn_blocking(move || read_preview(&lookup, roots))
            .await
            .ok()?;
        *mem = Some((reference, result.clone()));
        result
    }
}
pub(super) fn read_preview(reference: &str, roots: Vec<std::path::PathBuf>) -> Option<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::io::{Cursor, Read};
    let bytes = if let Some(name) = reference.strip_prefix("cover://") {
        if name.is_empty()
            || name.len() > 255
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        {
            return None;
        }
        let ext = std::path::Path::new(name)
            .extension()?
            .to_str()?
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            return None;
        }
        let mut data = None;
        for root in roots {
            let Ok(dir) = root.canonicalize() else {
                continue;
            };
            let Ok(path) = dir.join(name).canonicalize() else {
                continue;
            };
            if path.parent() != Some(&dir) {
                continue;
            };
            let Ok(file) = std::fs::File::open(path) else {
                continue;
            };
            if !file.metadata().ok()?.is_file() {
                continue;
            }
            let mut b = Vec::new();
            file.take(16 * 1024 * 1024 + 1).read_to_end(&mut b).ok()?;
            if b.len() > 16 * 1024 * 1024 {
                return None;
            };
            data = Some(b);
            break;
        }
        data?
    } else {
        let (head, b) = reference.split_once(',')?;
        if !matches!(
            head,
            "data:image/png;base64"
                | "data:image/webp;base64"
                | "data:image/jpeg;base64"
                | "data:image/jpg;base64"
        ) || b.len() > 22 * 1024 * 1024
        {
            return None;
        };
        STANDARD.decode(b).ok()?
    };
    let mime = match image::guess_format(&bytes).ok()? {
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::Jpeg => "image/jpeg",
        image::ImageFormat::WebP => "image/webp",
        _ => return None,
    };
    let (w, h) = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w as u64 * h as u64 > 32_000_000 {
        return None;
    }
    if bytes.len() <= 180000 {
        return Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
    }
    let mut rd = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let mut bounds = image::Limits::default();
    bounds.max_alloc = Some(160 << 20);
    rd.limits(bounds);
    let preview = rd.decode().ok()?.thumbnail(384, 384).to_rgb8();
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 78)
        .encode_image(&preview)
        .ok()?;
    (encoded.len() <= 180000)
        .then(|| format!("data:image/jpeg;base64,{}", STANDARD.encode(encoded)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browse_handles_evict_in_order_and_queue_stamp_rejects_identical_revisions_from_different_queues()
     {
        let mut h = Handles::default();
        let first = h.insert(View::Playlist("first".into()));
        let second = h.insert(View::Playlist("second".into()));
        for i in 0..2047 {
            h.insert(View::Playlist(i.to_string()));
        }
        assert_eq!(h.items.len(), 2048);
        assert!(!h.items.contains_key(&first));
        assert!(h.items.contains_key(&second));
        h.clear();
        assert!(h.items.is_empty());
        let mut s = WebQueueStamp::default();
        let old = s.publish("one", 1);
        assert_eq!(old, s.publish("one", 1));
        let new = s.publish("two", 1);
        assert!(s.resolve(old).is_err());
        assert_eq!(s.resolve(new).unwrap(), ("two".into(), 1));
    }
    #[test]
    fn artwork_preview_accepts_only_bounded_rasters_from_the_cover_cache() {
        use image::ImageEncoder;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("covers");
        std::fs::create_dir(&root).unwrap();
        let mut large = Vec::new();
        let mut n = 37u32;
        let bytes = (0..500 * 480 * 3)
            .map(|_| {
                n ^= n << 13;
                n ^= n >> 17;
                n ^= n << 5;
                n as u8
            })
            .collect::<Vec<_>>();
        image::codecs::png::PngEncoder::new(&mut large)
            .write_image(&bytes, 500, 480, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert!(large.len() > 180000);
        std::fs::write(root.join("fixture.png"), &large).unwrap();
        let uri = read_preview("cover://fixture.png", vec![root.clone()]).unwrap();
        assert!(uri.starts_with("data:image/jpeg;base64,") && uri.len() <= 250000);
        std::fs::write(d.path().join("outside.png"), &large).unwrap();
        for bad in [
            "cover://../outside.png",
            "file:///outside.png",
            "https://off-device.test/image.png",
            "data:image/svg+xml;base64,PHN2Zz4=",
            "data:image/png;base64,YmFk",
        ] {
            assert!(read_preview(bad, vec![root.clone()]).is_none(), "{bad}");
        }
    }
}
