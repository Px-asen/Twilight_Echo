//! Metadata links keep the originating search cursor and use the recording's source identity.
use super::*;
use serde_json::json;
use twilight_core::twilight_db::collection_search::Kind;
use twilight_core::{CollectionSearchPage, CollectionSearchRequest, SongSearchScope};
use twilight_shell::hub_pages::{StreamingPageModel, StreamingSearchStatus, StreamingTrackItem};

pub(crate) struct Origin {
    return_to: Option<TableOrigin>,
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
enum TableOrigin {
    Page(HistoryEntry),
    Recent(crate::provider_library::RecentLocation),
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

fn release_id(track: &serde_json::Value) -> Option<&serde_json::Value> {
    [&track["albumId"], &track["albumObj"]["id"]]
        .into_iter()
        .find(|id| identity(id).is_some())
}

/// Searching by title is only a way to find candidates. Never borrow a release
/// or credit from a different recording, even if all its display text matches.
fn same_recording<'a>(
    source: &str,
    track: &serde_json::Value,
    rows: &'a [serde_json::Value],
) -> Option<&'a serde_json::Value> {
    let prefix = format!("{source}:");
    let key = identity(&track["id"])?;
    let key = key.strip_prefix(&prefix).unwrap_or(&key);
    if key.is_empty() {
        return None;
    }
    let mut matches = rows.iter().filter(|row| {
        row["source"].as_str().is_none_or(|s| s == source)
            && identity(&row["id"]).is_some_and(|id| id.strip_prefix(&prefix).unwrap_or(&id) == key)
    });
    let row = matches.next()?;
    matches.next().is_none().then_some(row)
}

fn confirmed_artist(
    current: &serde_json::Value,
    credit: &serde_json::Value,
) -> Option<serde_json::Value> {
    let name = normalized(credit["name"].as_str()?);
    let credits = crate::provider_library::track_artists(current);
    let mut matches = credits
        .into_iter()
        .filter(|a| a["name"].as_str().is_some_and(|n| normalized(n) == name));
    let found = matches.next()?;
    (matches.next().is_none() && identity(&found["id"]).is_some()).then_some(found)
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
    let mut matching = candidates.iter().filter(|a| {
        identity(&a["id"]).is_some()
            && normalized(a["name"].as_str().unwrap_or_default()) == normalized(name)
    });
    let first = matching
        .next()
        .cloned()
        .ok_or_else(|| format!("未找到歌手「{name}」"))?;
    Ok((first, matching.next().is_some()))
}

async fn target(
    rt: &TwilightRuntime,
    source: &str,
    mut track: serde_json::Value,
    album: bool,
    mut artist: Option<serde_json::Value>,
    from_table: bool,
    cancel: Arc<AtomicBool>,
) -> Result<(Arc<CollectionSearchPage>, String, Option<String>), String> {
    let manager = rt.plugin_manager();
    let mut registration = manager
        .browse_identity(source)
        .await
        .map_err(|e| e.to_string())?;
    // Recent history can be opened at startup before Search has activated providers.
    if from_table && registration.is_none() {
        rt.collection_sources(cancel.clone())
            .await
            .map_err(|e| e.to_string())?;
        registration = manager
            .browse_identity(source)
            .await
            .map_err(|e| e.to_string())?;
    }
    let (provider, context) =
        registration.ok_or_else(|| format!("歌曲的音源「{source}」不可用"))?;
    let supports = |method| provider.supported_methods.iter().any(|m| m == method);
    let kind = if album { Kind::Albums } else { Kind::Artists };
    let needs_id = if album {
        release_id(&track).is_none()
    } else {
        artist
            .as_ref()
            .is_some_and(|a| identity(&a["id"]).is_none())
    };
    if from_table
        && needs_id
        && supports("searchSongs")
        && supports(if album {
            "fetchAlbumTracks"
        } else {
            "fetchArtistTopSongs"
        })
        && let Some(title) = track["title"].as_str().filter(|s| !s.trim().is_empty())
    {
        let result = rt
            .plugin_manager()
            .invoke_provider(
                &provider.plugin_id,
                &provider.id,
                "searchSongs",
                &[json!(title), json!(30), json!(0)],
                None,
            )
            .await;
        match result {
            Ok(v) => {
                if let Some(row) = v["items"]
                    .as_array()
                    .and_then(|rows| same_recording(source, &track, rows))
                {
                    if album {
                        if let Some(id) = release_id(row) {
                            track["albumId"] = id.clone();
                            if row["album"].as_str().is_some_and(|n| !n.trim().is_empty()) {
                                track["album"] = row["album"].clone();
                            }
                        }
                    } else if let Some(found) =
                        artist.as_ref().and_then(|a| confirmed_artist(row, a))
                    {
                        artist = Some(found);
                    }
                }
            }
            Err(e) if album || !supports("searchArtists") => return Err(e.to_string()),
            Err(_) => {} // A source-scoped artist lookup is still available.
        }
        if cancel.load(Ordering::Acquire) {
            return Err("读取详情已取消".into());
        }
    }
    let (mut item, notice) = if album {
        if !supports("fetchAlbumTracks") {
            return Err(format!("{} 不支持打开专辑详情", provider.name));
        }
        let id = release_id(&track).ok_or_else(|| "音源未提供专辑标识，无法打开详情".to_owned())?;
        (
            json!({"id":id,"name":track["album"],"artist":track["albumArtist"].as_str().filter(|s|!s.trim().is_empty()).or(track["artist"].as_str()).unwrap_or_default(),"cover":track["cover"],"coverSource":track["coverSource"]}),
            None,
        )
    } else {
        let artist = artist.ok_or_else(|| "歌曲的艺人信息已变化".to_string())?;
        if !supports("fetchArtistTopSongs") {
            return Err("当前音源暂不支持歌手详情".into());
        }
        let missing_artist_id = identity(&artist["id"]).is_none();
        if missing_artist_id && !supports("searchArtists") {
            return Err("音源未提供歌手标识，无法打开详情".into());
        }
        let candidates = if supports("searchArtists") && (!from_table || missing_artist_id) {
            let limit = 8;
            let response = rt
                .plugin_manager()
                .invoke_provider(
                    &provider.plugin_id,
                    &provider.id,
                    "searchArtists",
                    &[artist["name"].clone(), json!(limit), json!(0)],
                    None,
                )
                .await;
            match response {
                Ok(value) => {
                    let rows = value
                        .as_array()
                        .or_else(|| value["items"].as_array())
                        .cloned()
                        .unwrap_or_default();
                    if from_table
                        && missing_artist_id
                        && value["total"]
                            .as_u64()
                            .map_or(rows.len() >= limit, |total| total > rows.len() as u64)
                    {
                        // A first page cannot establish that a same-name artist is unique.
                        return Err(format!(
                            "音源未能确认歌手「{}」的标识",
                            artist["name"].as_str().unwrap_or_default()
                        ));
                    }
                    rows
                }
                Err(_) if identity(&artist["id"]).is_some() => vec![],
                Err(e) => return Err(e.to_string()),
            }
        } else {
            vec![]
        };
        let (artist, ambiguous) = resolve_artist(&artist, &candidates)?;
        if ambiguous && from_table {
            return Err(format!(
                "{} 有多位同名歌手「{}」，这首歌曲未提供可确认的歌手标识",
                provider.name,
                artist["name"].as_str().unwrap_or_default()
            ));
        }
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
    /// Single-link tables use the first credited artist, as on the provider's
    /// own track row. Recent can pass any individual structured credit instead.
    pub(in crate::app_controller) fn open_table_attribute(
        &mut self,
        track: serde_json::Value,
        album: bool,
        cx: &mut Context<Self>,
    ) {
        let artist = if album {
            None
        } else {
            let Some(a) = crate::provider_library::track_artists(&track)
                .into_iter()
                .find(|a| a["name"].as_str().is_some_and(|n| !n.trim().is_empty()))
            else {
                return;
            };
            Some(a)
        };
        self.open_table_credit(track, artist, cx);
    }

    fn table_credit_unavailable(&mut self, message: String, cx: &mut Context<Self>) {
        match self.shell.read(cx).model.active_page_id.as_str() {
            "recent" => self
                .provider_library
                .update(cx, |p, cx| p.set_recent_link_notice(message, cx)),
            "playlists" => self.local_pages.update(cx, |p, cx| {
                p.model.maintenance.playlist_action_notice = Some(message);
                cx.notify()
            }),
            _ => self.push_global_notice(
                twilight_ui::overlays::GlobalNoticeRequest::new(
                    twilight_ui::overlays::ToastKind::Warning,
                    message,
                ),
                cx,
            ),
        }
    }

    /// Resolve against the recorded source before leaving the table. Back can
    /// then restore the originating page, not a synthetic one-item search.
    pub(in crate::app_controller) fn open_table_credit(
        &mut self,
        track: serde_json::Value,
        artist: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let source = track["source"].as_str().unwrap_or_default().to_owned();
        if source.is_empty() || matches!(source.as_str(), "local" | "network") {
            return;
        }
        let album = artist.is_none();
        let name = if let Some(a) = &artist {
            a["name"].as_str()
        } else {
            track["album"].as_str()
        }
        .unwrap_or_default()
        .to_owned();
        if name.trim().is_empty() {
            return;
        }
        self.cancel_search_work();
        let request = self.search_request;
        let route = self.plugins_domain.navigation_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            target(&rt, &source, track, album, artist, true, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |app, cx| {
                if app.search_request != request
                    || app.plugins_domain.navigation_generation != route
                {
                    return;
                }
                let (page, key, _) = match result.map_err(|e| e.to_string()).and_then(|v| v) {
                    Ok(v) => v,
                    Err(e) => {
                        app.table_credit_unavailable(e, cx);
                        return;
                    }
                };
                let origin = app
                    .provider_library
                    .read(cx)
                    .recent_location()
                    .map(TableOrigin::Recent)
                    .unwrap_or_else(|| TableOrigin::Page(app.current_history_entry(cx)));
                app.remember_search_origin(Some(origin));
                app.navigate_page_root("search", false, cx);
                if let Ok(mut shared) = app.shared.lock() {
                    let m = &mut shared.streaming;
                    m.search_status.native = true;
                    m.search_source_filter = page.items[0]["providerId"]
                        .as_str()
                        .unwrap_or_default()
                        .into();
                    m.search_query = name;
                    m.search_kind = if album {
                        twilight_shell::hub_pages::StreamingSearchKind::Albums
                    } else {
                        twilight_shell::hub_pages::StreamingSearchKind::Artists
                    };
                }
                app.search_collections = Some(page);
                app.search_detail = None;
                app.open_search_collection(&key, 0, cx);
                app.sync_shell_chrome(cx);
            });
        })
        .detach();
    }

    pub(super) fn remember_search_metadata_origin(&mut self) {
        self.remember_search_origin(None);
    }
    fn remember_search_origin(&mut self, return_to: Option<TableOrigin>) {
        let m = self.shared.lock().unwrap().streaming.clone();
        self.search_metadata_origins.push(Origin {
            return_to,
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
        match origin.return_to {
            Some(TableOrigin::Page(page)) => self.visit_history(page, false, cx),
            Some(TableOrigin::Recent(place)) => {
                self.provider_library
                    .update(cx, |library, cx| library.restore_recent_location(place, cx));
                self.visit_history(HistoryEntry::Page("recent".into()), false, cx);
            }
            None => {}
        }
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
            target(
                &rt,
                &variant.source,
                variant.track,
                album,
                artist,
                false,
                cancel,
            )
            .await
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
        assert!(resolve_artist(&json!({"name":"同名"}), &[json!({"name":"同名"})]).is_err());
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

    #[test]
    fn legacy_table_lookup_requires_a_unique_recording_in_the_original_source() {
        let saved = json!({"id":"ncm:17","source":"ncm","title":"同名歌曲","album":"同名专辑"});
        let impostor = json!({"id":"ncm:99","source":"ncm","title":"同名歌曲","albumId":88});
        let other = json!({"id":"17","source":"qq","title":"同名歌曲","albumId":42});
        let exact = json!({"id":17,"source":"ncm","albumObj":{"id":"release:17"},
            "artists":[{"id":"first","name":"A"},{"id":"second","name":"B"}]});
        let rows = [impostor.clone(), other.clone(), exact.clone()];
        let found = same_recording("ncm", &saved, &rows).unwrap();
        assert_eq!(release_id(found), Some(&json!("release:17")));
        assert_eq!(
            confirmed_artist(found, &json!({"name":" B "})).unwrap()["id"],
            "second"
        );
        assert!(same_recording("ncm", &saved, &[impostor, other]).is_none());
        assert!(same_recording("ncm", &saved, &[exact.clone(), exact]).is_none());
        assert!(
            confirmed_artist(
                &json!({"artists":[{"name":"A","id":1},{"name":"A","id":2}]}),
                &json!({"name":"A"})
            )
            .is_none()
        );
    }
}
