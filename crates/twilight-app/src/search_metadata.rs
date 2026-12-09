//! Metadata links keep the originating search cursor and use the recording's source identity.
use super::*;
use serde_json::json;
use twilight_core::twilight_db::collection_search::Kind;
use twilight_core::{CollectionSearchPage, CollectionSearchRequest, SongSearchScope};
use twilight_shell::hub_pages::{StreamingPageModel, StreamingSearchStatus, StreamingTrackItem};

pub(crate) struct Origin {
    query: String,
    source: String,
    kind: twilight_shell::hub_pages::StreamingSearchKind,
    status: StreamingSearchStatus,
    rows: Vec<StreamingTrackItem>,
    total: usize,
    more: bool,
    selected: std::collections::BTreeSet<String>,
    songs: Option<Arc<twilight_core::SongSearchPage>>,
    collections: Option<Arc<CollectionSearchPage>>,
    detail: Option<Arc<twilight_core::CollectionDetail>>,
    offsets: Vec<usize>,
}

fn identity(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
fn normalized(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}
fn requested_artist(
    track: &serde_json::Value,
    id: Option<&str>,
    name: &str,
) -> Option<serde_json::Value> {
    if let Some(artists) = track["artists"].as_array().filter(|a| !a.is_empty()) {
        artists
            .iter()
            .find(|a| a["name"].as_str() == Some(name) && identity(&a["id"]).as_deref() == id)
            .cloned()
    } else if track["artist"].as_str() == Some(name)
        && identity(&track["artistId"]).as_deref() == id
    {
        Some(json!({"id":track["artistId"], "name":name}))
    } else {
        None
    }
}
fn resolve_artist(
    request: &serde_json::Value,
    candidates: &[serde_json::Value],
) -> Result<(serde_json::Value, bool), String> {
    if let Some(id) = identity(&request["id"]) {
        return Ok((
            candidates
                .iter()
                .find(|a| identity(&a["id"]).as_ref() == Some(&id))
                .cloned()
                .unwrap_or_else(|| request.clone()),
            false,
        ));
    }
    let name = request["name"].as_str().unwrap_or_default();
    let mut matching = candidates
        .iter()
        .filter(|a| normalized(a["name"].as_str().unwrap_or_default()) == normalized(name));
    let first = matching
        .next()
        .cloned()
        .ok_or_else(|| format!("未找到歌手「{name}」"))?;
    Ok((first, matching.next().is_some()))
}

async fn target(
    rt: &TwilightRuntime,
    source: &str,
    track: serde_json::Value,
    album: bool,
    artist: Option<serde_json::Value>,
    cancel: Arc<AtomicBool>,
) -> Result<(Arc<CollectionSearchPage>, String, Option<String>), String> {
    let (provider, context) = rt
        .plugin_manager()
        .browse_identity(source)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "当前音源不可用".to_string())?;
    let supports = |method| provider.supported_methods.iter().any(|m| m == method);
    let kind = if album { Kind::Albums } else { Kind::Artists };
    let (mut item, notice) = if album {
        if !supports("fetchAlbumTracks") || identity(&track["albumId"]).is_none() {
            return Err("当前音源暂不支持这首歌曲的专辑详情".into());
        }
        (
            json!({"id":track["albumId"],"name":track["album"],"artist":track["albumArtist"].as_str().filter(|s|!s.trim().is_empty()).or(track["artist"].as_str()).unwrap_or_default(),"cover":track["cover"],"coverSource":track["coverSource"]}),
            None,
        )
    } else {
        let artist = artist.ok_or_else(|| "歌曲的艺人信息已变化".to_string())?;
        if !supports("fetchArtistTopSongs")
            || (identity(&artist["id"]).is_none() && !supports("searchArtists"))
        {
            return Err("当前音源暂不支持歌手详情".into());
        }
        let candidates = if supports("searchArtists") {
            let response = rt
                .plugin_manager()
                .invoke_provider(
                    &provider.plugin_id,
                    &provider.id,
                    "searchArtists",
                    &[artist["name"].clone(), json!(8), json!(0)],
                    None,
                )
                .await;
            match response {
                Ok(value) => value
                    .as_array()
                    .or_else(|| value["items"].as_array())
                    .cloned()
                    .unwrap_or_default(),
                Err(_) if identity(&artist["id"]).is_some() => vec![],
                Err(e) => return Err(e.to_string()),
            }
        } else {
            vec![]
        };
        let (artist, ambiguous) = resolve_artist(&artist, &candidates)?;
        let notice = ambiguous.then(|| {
            format!(
                "有多位歌手叫「{}」，已打开搜索结果中排最前的一位",
                artist["name"].as_str().unwrap_or_default()
            )
        });
        (artist, notice)
    };
    if cancel.load(Ordering::Acquire) {
        return Err("读取详情已取消".into());
    }
    let current = rt
        .plugin_manager()
        .browse_identity(source)
        .await
        .map_err(|e| e.to_string())?;
    if current.is_none_or(|(p, c)| p.plugin_id != provider.plugin_id || c != context) {
        return Err("浏览账号或音源已变化，请重新打开详情".into());
    }
    item["providerId"] = json!(provider.id);
    item["providerName"] = json!(provider.name);
    item["kind"] = json!(kind.as_str());
    if item["cover"].is_null() && !item["picUrl"].is_null() {
        item["cover"] = item["picUrl"].clone();
    }
    let key = twilight_core::collection_key(&item);
    let page = CollectionSearchPage {
        request: CollectionSearchRequest {
            query: String::new(),
            kind,
            scope: SongSearchScope::Provider(source.into()),
            limit: 30,
            offset: 0,
        },
        items: vec![item],
        total: 1,
        has_more: false,
        warnings: vec![],
        sources: vec![],
        local: None,
    };
    Ok((Arc::new(page), key, notice))
}

impl TwilightDesktopApp {
    pub(super) fn remember_search_metadata_origin(&mut self) {
        let m = self.shared.lock().unwrap().streaming.clone();
        self.search_metadata_origins.push(Origin {
            query: m.search_query,
            source: m.search_source_filter,
            kind: m.search_kind,
            status: m.search_status,
            rows: m.search_tracks,
            total: m.search_total,
            more: m.search_has_more,
            selected: m.selected_track_ids,
            songs: self.search_song_page.clone(),
            collections: self.search_collections.clone(),
            detail: self.search_detail.clone(),
            offsets: self.search_detail_offsets.clone(),
        });
    }
    pub(in crate::app_controller) fn restore_search_metadata_origin(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(origin) = self.search_metadata_origins.pop() else {
            return false;
        };
        self.cancel_search_work();
        self.search_song_page = origin.songs;
        self.search_collections = origin.collections;
        self.search_detail = origin.detail;
        self.search_detail_offsets = origin.offsets;
        let mut rows = origin.rows;
        // Restore the very same ordered rows, including grouped variants, covers
        // and download capabilities. Only favorites can have changed in detail.
        if let (Some(rt), Some(page)) = (&self.runtime, &self.search_song_page) {
            let tracks: Vec<_> = rows
                .iter()
                .filter_map(|r| page.row(&r.id).map(|v| v.track.clone()))
                .collect();
            if tracks.len() == rows.len()
                && let Ok(likes) = twilight_core::twilight_db::music_search::favorite_states(
                    rt.app().db(),
                    &tracks,
                )
            {
                for (r, liked) in rows.iter_mut().zip(likes) {
                    r.liked = liked;
                }
            }
        }
        if let Ok(mut shared) = self.shared.lock() {
            let m: &mut StreamingPageModel = &mut shared.streaming;
            m.search_query = origin.query;
            m.search_source_filter = origin.source;
            m.search_kind = origin.kind;
            m.search_status = origin.status;
            m.search_tracks = rows;
            m.search_total = origin.total;
            m.search_has_more = origin.more;
            m.selected_track_ids = origin.selected;
            m.search_loading = false;
            m.search_error = None;
        }
        self.sync_search_playlist_capability(cx);
        cx.notify();
        true
    }
    pub(super) fn open_search_metadata(
        &mut self,
        key: &str,
        album: bool,
        artist_id: Option<&str>,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(variant) = self
            .search_song_page
            .as_ref()
            .and_then(|p| p.row(key))
            .cloned()
        else {
            return;
        };
        let allowed = self.shared.lock().is_ok_and(|s| {
            !s.streaming.search_loading
                && !s.streaming.search_status.busy
                && s.streaming
                    .search_status
                    .metadata_links
                    .get(key)
                    .is_some_and(|links| {
                        if album {
                            links.album
                        } else {
                            links.artists.iter().any(|a| {
                                a.enabled && a.id.as_deref() == artist_id && a.name == name
                            })
                        }
                    })
        });
        if !allowed {
            return;
        }
        if variant.local {
            self.open_search_track_local_entity(key, album, name, cx);
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let artist = (!album)
            .then(|| requested_artist(&variant.track, artist_id, name))
            .flatten();
        if !album && artist.is_none() {
            return;
        }
        self.remember_search_metadata_origin();
        self.cancel_search_work();
        let request = self.search_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        if let Ok(mut shared) = self.shared.lock() {
            shared.streaming.search_loading = true;
            shared.streaming.search_error = None;
            shared.streaming.search_status.detail =
                Some(twilight_shell::hub_pages::StreamingCollectionItem {
                    key: String::new(),
                    kind: if album {
                        twilight_shell::hub_pages::StreamingSearchKind::Albums
                    } else {
                        twilight_shell::hub_pages::StreamingSearchKind::Artists
                    },
                    title: name.into(),
                    subtitle: if album {
                        variant.track["artist"].as_str().unwrap_or_default().into()
                    } else {
                        String::new()
                    },
                    cover: None,
                    count: None,
                    provider: variant.source_name.clone(),
                });
        }
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            target(&rt, &variant.source, variant.track, album, artist, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |app, cx| {
                if app.search_request != request {
                    return;
                }
                match result.map_err(|e| e.to_string()).and_then(|v| v) {
                    Ok((page, key, notice)) => {
                        app.search_collections = Some(page);
                        app.search_detail = None;
                        app.open_search_collection(&key, 0, cx);
                        if let Some(notice) = notice {
                            if let Ok(mut s) = app.shared.lock() {
                                s.streaming.search_status.notice = Some(notice);
                            }
                        }
                    }
                    Err(error) => {
                        app.restore_search_metadata_origin(cx);
                        if let Ok(mut s) = app.shared.lock() {
                            s.streaming.search_status.action_error =
                                Some(crate::search_page::format_failure(&error));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credited_identity_wins_and_name_fallback_preserves_provider_order() {
        let rows = vec![
            json!({"id":1,"name":"同名"}),
            json!({"id":"2","name":"同名"}),
        ];
        assert_eq!(
            resolve_artist(&json!({"id":2,"name":"同名"}), &rows).unwrap(),
            (rows[1].clone(), false)
        );
        assert_eq!(
            resolve_artist(&json!({"name":" 同 名 "}), &rows).unwrap(),
            (rows[0].clone(), true)
        );
        assert!(resolve_artist(&json!({"name":"missing"}), &rows).is_err());
        assert_eq!(
            resolve_artist(&json!({"id":99,"name":"known"}), &[])
                .unwrap()
                .0["id"],
            99
        );
        let track = json!({"artist":"A / B","artists":[{"id":1,"name":"A"},{"id":2,"name":"B"}]});
        assert_eq!(requested_artist(&track, Some("2"), "B").unwrap()["id"], 2);
        assert!(requested_artist(&track, Some("1"), "B").is_none());
    }
}
