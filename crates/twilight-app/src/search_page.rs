//! Search page projection. Full source snapshots and playable addresses stay in the runtime.
use crate::library_projection::CoverResolver;
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::twilight_db::music_search::favorite_states;
use twilight_core::{
    CoreResult, SongSearchPage, SongSearchRequest, SongSearchScope, TwilightRuntime,
};
use twilight_shell::hub_pages::{StreamingCollectionItem, StreamingSearchKind, StreamingTrackItem};
pub type MetadataLinks = BTreeMap<String, twilight_shell::hub_pages::SearchMetadataLinks>;

pub fn artist_links(track: &serde_json::Value) -> Vec<twilight_shell::hub_pages::SearchArtistLink> {
    use twilight_shell::hub_pages::SearchArtistLink;
    if let Some(artists) = track["artists"].as_array().filter(|a| !a.is_empty()) {
        artists.iter().map(|a| SearchArtistLink {
            id: id_string(&a["id"]), name: a["name"].as_str().unwrap_or_default().to_owned(), enabled: false,
        }).collect()
    } else {
        vec![SearchArtistLink { id: id_string(&track["artistId"]), name: track["artist"].as_str().unwrap_or_default().to_owned(), enabled: false }]
    }
}

fn links_for(track: &serde_json::Value, local: bool, methods: &[String]) -> twilight_shell::hub_pages::SearchMetadataLinks {
    let supports = |method| methods.iter().any(|m| m == method);
    let mut artists = artist_links(track);
    for artist in &mut artists {
        artist.enabled = !artist.name.trim().is_empty() && (local || supports("fetchArtistTopSongs") && (artist.id.is_some() || supports("searchArtists")));
    }
    twilight_shell::hub_pages::SearchMetadataLinks {
        artist: artists.iter().any(|a| a.enabled),
        album: !track["album"].as_str().unwrap_or_default().trim().is_empty()
            && (local || id_string(&track["albumId"]).is_some() && supports("fetchAlbumTracks")),
        artists,
    }
}

pub async fn metadata_links(runtime: &TwilightRuntime, songs: &SongSearchPage) -> MetadataLinks {
    let providers = runtime.plugin_manager().list_registered_providers().await;
    links_from_sources(songs,&providers)
}

fn links_from_sources(songs: &SongSearchPage, providers: &[twilight_core::twilight_plugins::TwilightMediaProviderRegistration]) -> MetadataLinks {
    songs.items.iter().filter_map(|v| {
        let methods = providers.iter().find(|p| p.id == v.source).map(|p| p.supported_methods.as_slice()).unwrap_or_default();
        Some((SongSearchPage::row_key(&v.track).ok()?, links_for(&v.track, v.local, methods)))
    }).collect()
}

#[derive(Debug, Clone)]
pub struct Page {
    pub songs: Option<Arc<SongSearchPage>>,
    pub collections: Option<Arc<twilight_core::CollectionSearchPage>>,
    pub collection_rows: Vec<StreamingCollectionItem>,
    pub total: usize,
    pub has_more: bool,
    pub rows: Vec<StreamingTrackItem>,
    pub metadata_links: MetadataLinks,
    pub sources: Option<Vec<SourceChoice>>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SourceChoice {
    pub id: String,
    pub name: String,
    pub kinds: Vec<StreamingSearchKind>,
    pub icon: String,
    pub available: bool,
}

impl SourceChoice {
    pub fn builtin(id: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kinds: StreamingSearchKind::all().to_vec(),
            icon: if id=="all" { "bolt" } else { "desktop" }.into(),
            available: true,
        }
    }
}

/// Picker capabilities differ from unified search dispatch: a source may only offer
/// playlist search. Keep it in the picker even when the current tab is Songs.
async fn source_choices(
    runtime: &TwilightRuntime,
    scope: &SongSearchScope,
) -> Option<Vec<SourceChoice>> {
    if *scope == SongSearchScope::Local {
        return None;
    }
    Some(choices_for(
        runtime
            .plugin_manager()
            .list_providers_in_registration_order()
            .await,
    ))
}

fn choices_for(
    providers: Vec<twilight_core::twilight_plugins::TwilightMediaProviderRegistration>,
) -> Vec<SourceChoice> {
    let mut choices = vec![
        SourceChoice::builtin("all", "全部音源"),
        SourceChoice::builtin("local", "本地音乐"),
    ];
    for p in providers {
        let kinds = provider_kinds(&p);
        if !kinds.is_empty() {
            choices.push(SourceChoice {
                icon: p.ui.as_ref().and_then(|ui| ui.icon.split_whitespace().find_map(|c|c.strip_prefix("pi-"))).unwrap_or("cloud").into(),
                id: p.id,
                name: p.name,
                kinds,
                available: p.health.as_ref().is_none_or(|h| h["available"] != false),
            });
        }
    }
    choices
}

fn provider_kinds(
    p: &twilight_core::twilight_plugins::TwilightMediaProviderRegistration,
) -> Vec<StreamingSearchKind> {
    use StreamingSearchKind::*;
    use twilight_core::twilight_plugins::types::TwilightMediaProviderCapability as Cap;
    [
        (Songs, Cap::Search, "searchSongs"),
        (Albums, Cap::Search, "searchAlbums"),
        (Artists, Cap::Search, "searchArtists"),
        (Playlists, Cap::Playlist, "searchPlaylists"),
    ]
    .into_iter()
    .filter(|(_, cap, method)| {
        p.capabilities.contains(cap) && p.supported_methods.iter().any(|m| m == method)
    })
    .map(|(k, _, _)| k)
    .collect()
}

/// Title-bar Back unwinds a detail before clearing its underlying search.
pub fn back_action(
    model: &twilight_shell::hub_pages::StreamingPageModel,
) -> Option<twilight_shell::hub_pages::StreamingAction> {
    use twilight_shell::hub_pages::StreamingAction;
    if !model.search_status.native {
        return None;
    }
    if model.search_status.detail.is_some() {
        Some(StreamingAction::CloseDetail)
    } else if !model.search_query.trim().is_empty() {
        Some(StreamingAction::SubmitSearch(String::new()))
    } else {
        None
    }
}

pub fn format_failure(error: &str) -> String {
    crate::provider_message::display(error)
}

pub async fn search(
    runtime: Arc<TwilightRuntime>,
    query: String,
    source: String,
    offset: usize,
    kind: StreamingSearchKind,
    cancel: Arc<AtomicBool>,
) -> CoreResult<Page> {
    let scope = match source.as_str() {
        "" | "all" => SongSearchScope::All,
        "local" => SongSearchScope::Local,
        _ => SongSearchScope::Provider(source),
    };
    if query.trim().is_empty() {
        // Clearing the input is immediate; refreshing the source menu does not search the
        // library, touch the network-library store, or ask providers for media.
        let sources = if scope == SongSearchScope::Local {
            None
        } else {
            let (providers, _) = runtime.collection_sources(cancel).await?;
            Some(choices_for(providers))
        };
        return Ok(Page {
            songs: None,
            collections: None,
            collection_rows: Vec::new(),
            total: 0,
            has_more: false,
            rows: Vec::new(),
            metadata_links: BTreeMap::new(),
            sources,
            warnings: Vec::new(),
        });
    }
    if kind != StreamingSearchKind::Songs {
        let collection_kind = match kind {
            StreamingSearchKind::Albums => {
                twilight_core::twilight_db::collection_search::Kind::Albums
            }
            StreamingSearchKind::Artists => {
                twilight_core::twilight_db::collection_search::Kind::Artists
            }
            _ => twilight_core::twilight_db::collection_search::Kind::Playlists,
        };
        let page = Arc::new(
            runtime
                .search_collections(
                    twilight_core::CollectionSearchRequest {
                        query,
                        kind: collection_kind,
                        scope: scope.clone(),
                        limit: 30,
                        offset,
                    },
                    cancel,
                )
                .await?,
        );
        let covers = CoverResolver::new(&runtime);
        return Ok(Page {
            total: page.total,
            has_more: page.has_more,
            collection_rows: page
                .items
                .iter()
                .map(|item| collection_row(item, &covers))
                .collect(),
            sources: source_choices(&runtime, &scope).await,
            warnings: page.warnings.iter().map(|s| format_failure(s)).collect(),
            collections: Some(page),
            songs: None,
            rows: Vec::new(),
            metadata_links: BTreeMap::new(),
        });
    }
    let songs = Arc::new(
        runtime
            .search_songs_scoped(
                SongSearchRequest {
                    query,
                    limit: 30,
                    offset,
                    local_only: false,
                },
                scope.clone(),
                cancel,
            )
            .await?,
    );
    let sources = source_choices(&runtime, &scope).await;
    let warnings = songs
        .health
        .values()
        .filter(|p| scope == SongSearchScope::All && p.searchable && !p.available)
        .map(|p| {
            format!(
                "{}：{}",
                p.provider_name,
                format_failure(p.last_error.as_deref().unwrap_or("音源不可用"))
            )
        })
        .collect();
    let providers = runtime.plugin_manager().list_registered_providers().await;
    let download_providers: std::collections::HashSet<String> = providers.iter()
        .filter(|p| {
            p.health.as_ref().is_none_or(|h| h["available"] != false)
                && p.supported_methods.iter().any(|m| m == "createDownload")
        })
        .map(|p| p.id.clone())
        .collect();
    let rows = project_song_rows(
        &runtime,
        &songs,
        scope == SongSearchScope::All,
        matches!(scope, SongSearchScope::Provider(_)),
        &download_providers,
    )?;
    let metadata_links = links_from_sources(&songs, &providers);
    Ok(Page {
        total: songs.total,
        has_more: songs.has_more,
        songs: Some(songs),
        collections: None,
        collection_rows: Vec::new(),
        rows,
        metadata_links,
        sources,
        warnings,
    })
}
pub fn song_rows(
    runtime: &TwilightRuntime,
    songs: &SongSearchPage,
    grouped: bool,
) -> CoreResult<Vec<StreamingTrackItem>> {
    project_song_rows(
        runtime,
        songs,
        grouped,
        true,
        &std::collections::HashSet::new(),
    )
}
fn id_string(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
fn project_song_rows(
    runtime: &TwilightRuntime,
    songs: &SongSearchPage,
    grouped: bool,
    with_art: bool,
    download_providers: &std::collections::HashSet<String>,
) -> CoreResult<Vec<StreamingTrackItem>> {
    let db = runtime.app().db();
    let covers = CoverResolver::new(runtime);
    let mut tracks = Vec::new();
    if grouped {
        for group in &songs.logical_items {
            if group.preference_unavailable {
                tracks.extend(group.variants.iter().map(|v| &v.track));
            } else {
                tracks.push(&group.preferred_track);
            }
        }
    } else {
        tracks.extend(songs.items.iter().map(|v| &v.track));
    }
    let labels = songs
        .items
        .iter()
        .map(|v| Ok((SongSearchPage::row_key(&v.track)?, v.source_name.clone())))
        .collect::<twilight_core::twilight_db::DbResult<BTreeMap<_, _>>>()?;
    let mut rows = Vec::new();
    let favorites = favorite_states(db, &tracks.iter().map(|t| (*t).clone()).collect::<Vec<_>>())?;
    for (track, liked) in tracks.into_iter().zip(favorites) {
        let key = SongSearchPage::row_key(track)?;
        let text = |field: &str| track[field].as_str().unwrap_or("").to_owned();
        let source = track["source"].as_str().unwrap_or("local");
        let artist_id = id_string(&track["artistId"]).or_else(|| {
            track["artists"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|a| id_string(&a["id"]))
        });
        let album_id = id_string(&track["albumId"])
            .or_else(|| id_string(&track["albumObj"]["id"]));
        let mv_id = id_string(&track["mvId"])
            .or_else(|| id_string(&track["mv"]))
            .filter(|id| id != "0");
        let downloadable = source != "local"
            && source != "network"
            && download_providers.contains(source);
        rows.push(StreamingTrackItem {
            id: key.clone(),
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            artist_id,
            album_id,
            duration_sec: track["duration"].as_f64().unwrap_or(0.),
            cover_url: with_art.then(||covers.search_reference(track)).flatten(),
            explicit: track["isExplicit"] == true,
            liked,
            downloadable,
            mv_id,
            source_label: labels.get(&key).cloned(),
            cloud_song_id: None,
            bitrate_kbps: track["bitrate"].as_u64().map(|n| n as u32),
            file_size_bytes: track["size"].as_u64(),
        });
    }
    Ok(rows)
}
pub use twilight_core::collection_key;
pub fn collection_row(item: &serde_json::Value, covers: &CoverResolver) -> StreamingCollectionItem {
    StreamingCollectionItem {
        key: collection_key(item),
        kind: match item["kind"].as_str() {
            Some("albums") => StreamingSearchKind::Albums,
            Some("artists") => StreamingSearchKind::Artists,
            _ => StreamingSearchKind::Playlists,
        },
        title: item["name"].as_str().unwrap_or("").into(),
        subtitle: item["artist"]
            .as_str()
            .or_else(|| item["creatorName"].as_str())
            .unwrap_or("")
            .into(),
        cover:covers.search_reference(item),
        count: item["trackCount"]
            .as_u64()
            .or_else(|| item["musicSize"].as_u64())
            .map(|n| n as usize),
        provider: item["providerName"].as_str().unwrap_or("").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn metadata_capabilities_keep_each_credit_and_require_real_detail_methods() {
        let track=json!({"artist":"A / B","album":"Record","albumId":"release-2","artists":[{"id":1,"name":"A"},{"name":"B"}]});
        let links=links_for(&track,false,&["fetchArtistTopSongs".into()]);
        assert!(links.artists[0].enabled);assert!(!links.artists[1].enabled);assert!(!links.album);
        let links=links_for(&track,false,&["fetchArtistTopSongs".into(),"searchArtists".into(),"fetchAlbumTracks".into()]);
        assert!(links.artists.iter().all(|a|a.enabled));assert!(links.album);assert_eq!(links.artists[0].id.as_deref(),Some("1"));
        assert!(!links_for(&json!({"album":"Record"}),false,&["fetchAlbumTracks".into()]).album);
        let local=links_for(&track,true,&[]);assert!(local.album&&local.artists.iter().all(|a|a.enabled));
    }
    #[test]
    fn picker_uses_declared_capability_and_concrete_method() {
        let mut p = serde_json::from_value(json!({"id":"p","name":"P","pluginId":"example","capabilities":["playlist"], "supportedMethods":["searchPlaylists","searchSongs","searchAlbums"]})).unwrap();
        assert_eq!(provider_kinds(&p), vec![StreamingSearchKind::Playlists]);
        p.capabilities =
            vec![twilight_core::twilight_plugins::types::TwilightMediaProviderCapability::Search];
        assert_eq!(
            provider_kinds(&p),
            vec![StreamingSearchKind::Songs, StreamingSearchKind::Albums]
        );
    }
}
