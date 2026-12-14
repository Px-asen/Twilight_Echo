//! Database-backed pages for native palette results; no first-500 projection dependency.
use std::sync::{Arc, atomic::AtomicBool};
use twilight_core::{
    AppLocale, CoreResult, pick,
    twilight_db::{TwilightDb, logical_tracks, music_search, personal::list_playlists},
};
use twilight_pages::command_palette::{Row, Target, normalized};
#[derive(Debug, Clone, Default)]
pub struct SearchPage {
    pub rows: Vec<Row>,
    pub has_more: bool,
    pub songs: Option<Arc<twilight_core::SongSearchPage>>,
    pub provider_errors: Vec<String>,
}
pub async fn search_runtime(
    runtime: Arc<twilight_core::TwilightRuntime>,
    query: String,
    offset: usize,
    cancel: Arc<AtomicBool>,
) -> CoreResult<SearchPage> {
    let mut result = search_songs_runtime(runtime.clone(), query.clone(), offset, cancel).await?;
    let db = runtime.app().db().clone();
    tokio::task::spawn_blocking(move || {
        append_playlists(&db, &query, offset, &mut result, runtime.app().resolved_locale())?;
        Ok(result)
    })
    .await
    .map_err(|e| twilight_core::CoreError::Conflict(e.to_string()))?
}

/// The palette keeps its complete local playlist index separate from cancellable song pages.
pub async fn search_songs_runtime(
    runtime: Arc<twilight_core::TwilightRuntime>,
    query: String,
    offset: usize,
    cancel: Arc<AtomicBool>,
) -> CoreResult<SearchPage> {
    let page = Arc::new(
        runtime
            .search_songs(
                twilight_core::SongSearchRequest {
                    query: query.clone(),
                    offset,
                    limit: 20,
                    local_only: false,
                },
                cancel,
            )
            .await?,
    );
    let mut result = SearchPage {
        has_more: page.has_more,
        provider_errors: page
            .health
            .values()
            .filter(|h| h.searchable && !h.available)
            .map(|h| h.provider_name.clone())
            .collect(),
        songs: Some(page.clone()),
        ..Default::default()
    };
    let locale = runtime.app().resolved_locale();
    for group in &page.logical_items {
        let track = &group.preferred_track;
        let source_key = twilight_core::twilight_db::playlist_migration::source_key(track)?;
        let preferred = group
            .variants
            .iter()
            .find(|v| {
                twilight_core::twilight_db::playlist_migration::source_key(&v.track)
                    .as_ref()
                    .ok()
                    == Some(&source_key)
            })
            .or_else(|| group.variants.first());
        let text = |key: &str| track[key].as_str().unwrap_or("");
        result.rows.push(Row {
            id: format!("song:{}:{}", text("source"), text("id")),
            title: text("title").into(),
            description: format!(
                "{} · {} · {}",
                text("artist"),
                text("album"),
                if text("source") == "local" && locale == AppLocale::EnUs {
                    "Local music"
                } else {
                    preferred.map_or(text("source"), |v| v.source_name.as_str())
                }
            ),
            terms: String::new(),
            group: pick(locale, "歌曲", "Tracks").into(),
            disabled: if group.preference_unavailable {
                Some(pick(locale, "偏好来源未载入，请在歌曲信息的版本管理中选择来源",
                    "Preferred source unavailable. Choose a source under Versions in track info.").into())
            } else if preferred.is_some_and(|v| !v.provider_available) {
                Some(pick(locale, "当前音源不可用", "Source unavailable").into())
            } else {
                None
            },
            target: Target::Song(source_key),
        });
    }
    Ok(result)
}
pub fn search(db: &TwilightDb, query: &str, offset: usize) -> CoreResult<SearchPage> {
    let mut result = SearchPage::default();
    if query.trim_start().starts_with('>') {
        return Ok(result);
    }
    if !query.trim().is_empty() {
        let page = music_search::page(db, query, offset, 20, None)?;
        result.has_more = page.has_more;
        let variants = page
            .items
            .iter()
            .map(|(_, data)| {
                logical_tracks::Variant::new(data.clone(), None, Some("本地音乐"), true, 1.)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let groups = logical_tracks::build(variants, &page.versions)?;
        for group in groups {
            let Some((track, _)) = page
                .items
                .iter()
                .find(|(track, _)| group.preferred_track["id"] == track.id)
            else {
                continue;
            };
            result.rows.push(Row {
                id: format!("song:{}:{}", track.source, track.id),
                title: track.title.clone(),
                description: format!(
                    "{} · {} · {}",
                    track.artist,
                    track.album,
                    if track.source == "local" {
                        "本地音乐"
                    } else {
                        &track.source
                    }
                ),
                terms: String::new(),
                group: "歌曲".into(),
                disabled: group
                    .preference_unavailable
                    .then(|| "偏好来源未载入，请在歌曲信息的版本管理中选择来源".into()),
                target: Target::Track(Box::new(track.clone())),
            });
        }
        music_search::confirm(db, page.library_revision, &page.version_stamp)?;
    }
    append_playlists(db, query, offset, &mut result, AppLocale::ZhCn)?;
    Ok(result)
}
fn append_playlists(
    db: &TwilightDb,
    query: &str,
    offset: usize,
    result: &mut SearchPage,
    locale: AppLocale,
) -> CoreResult<()> {
    let q = normalized(query);
    let playlists = local_playlists_for(db, locale)?
        .into_iter()
        .filter(|p| normalized(&p.title).contains(&q))
        .collect::<Vec<_>>();
    result.has_more |= playlists.len() > offset + 20;
    result.rows.extend(playlists.into_iter().skip(offset).take(20));
    Ok(())
}

/// Load the whole saved playlist list once per palette opening, before query paging.
pub fn local_playlists(db: &TwilightDb) -> CoreResult<Vec<Row>> {
    local_playlists_for(db, AppLocale::ZhCn)
}

pub(crate) fn local_playlists_for(db: &TwilightDb, locale: AppLocale) -> CoreResult<Vec<Row>> {
    Ok(list_playlists(db)?.into_iter().map(|playlist| Row {
            id: format!("playlist:{}", playlist.id),
            title: playlist.name,
            description: format!(
                "{} {} · {}",
                playlist.item_count,
                pick(locale, "首", if playlist.item_count == 1 { "track" } else { "tracks" }),
                if playlist.kind == "aggregate" {
                    pick(locale, "聚合歌单", "Combined playlist")
                } else {
                    pick(locale, "本地歌单", "Local playlist")
                }
            ),
            terms: String::new(),
            group: pick(locale, "歌单", "Playlists").into(),
            disabled: None,
            target: Target::Playlist(playlist.id),
        }).collect())
}
