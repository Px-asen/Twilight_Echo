//! Database-backed desktop library projections. Home previews never define library totals.

#[path="home_shelves_projection.rs"] pub(crate) mod home_shelves;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use twilight_core::twilight_db::library::{
    LibraryQuery, LibrarySort, TrackRecord, get_track_by_id, query_device_recent,
    query_library_overview,
};
use twilight_core::twilight_db::personal::list_playlists;
use chrono::{Datelike, NaiveDate};
use twilight_core::{TwilightRuntime, library_view::LibraryView, utc_day_key_from_epoch_ms};
use twilight_pages::local_pages::{
    AlbumSummaryItem, AnalyticsArtistItem, AnalyticsFormatItem, AnalyticsRankingsSort,
    AnalyticsTrackItem, AnalyticsV2Model, ArtistProfileModel, GenreSummaryItem, LibraryRowsSource,
    LibraryTrackItem, ListeningAnalyticsModel, LocalPagesViewModel, NcmToplistCard,
    PlaylistCardItem, RowsReadError,
};

fn format_badge(file_name: &str, codec: &str) -> String {
    let codec = codec.to_ascii_uppercase();
    if std::path::Path::new(file_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m4a"))
    {
        match codec.as_str() {
            "AAC" | "ALAC" => return format!("M4A · {codec}"),
            // Includes the container label saved by older library scans.
            "MP4" | "" => return "M4A".into(),
            _ => {}
        }
    }
    codec
}

/// NetEase scales a cover to the size named in its address, and never above the original. Its
/// addresses arrive naming 600 px or nothing, which the loader reads as 500.
fn largest(origin: &str) -> String {
    let bare = origin.split('?').next().unwrap_or(origin);
    let host = bare.split("//").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or("");
    if host.ends_with(".music.126.net") { format!("{bare}?param=1024y1024") } else { origin.to_owned() }
}

#[derive(Clone)]
pub struct CoverResolver {
    roots: Vec<PathBuf>,
    artwork:Option<Arc<twilight_core::ArtworkBroker>>,
}

impl CoverResolver {
    pub fn new(runtime: &TwilightRuntime) -> Self {
        let paths = runtime.app().paths();
        let mut roots = vec![paths.cover_cache_dir.clone()];
        if let Some(profile) = &paths.legacy_userdata_dir {
            roots.extend([
                profile.join("music-cache/cover-cache"),
                profile.join("cover-cache"),
            ]);
        }
        Self { roots,artwork:Some(runtime.artwork().clone()) }
    }

    pub fn resolve(&self, reference: Option<&str>) -> Option<String> {
        let reference = reference?;
        if reference.starts_with("data:image/") {
            return Some(reference.into());
        }
        let reference = reference.strip_prefix("cover://").unwrap_or(reference);
        for root in &self.roots {
            let path = root.join(reference);
            if path.is_file() {
                return Some(crate::seed::path_to_file_uri(&path));
            }
        }
        None
    }

    /// Public search cards expose a cache handle, never a provider-supplied filesystem path.
    pub fn provider_reference(&self,dto:&serde_json::Value,fields:&[&str])->Option<String>{
        fields.iter().filter_map(|key|dto[*key].as_str()).find_map(|s|{
            let s=s.trim();if s.starts_with("data:image/")||s.starts_with("twilight-media://image/native-"){Some(s.into())}else{self.search_cover(s)}
        }).or_else(||fields.iter().filter_map(|key|dto[*key].as_str()).find(|s|s.starts_with("http://")||s.starts_with("https://")||s.starts_with("//")).map(str::to_owned))
    }
    pub fn search_reference(&self,dto:&serde_json::Value)->Option<String>{
        let s=self.provider_reference(dto,&["coverSource","cover","coverUrl","picUrl"])?;
        if s.starts_with("https://")||s.starts_with("http://")||s.starts_with("//"){return self.artwork.as_ref()?.grant(&s)}
        Some(s)
    }
    pub fn display(&self,reference:&str,size:twilight_core::ArtworkSize)->Option<String>{
        if reference.starts_with("https://")||reference.starts_with("http://")||reference.starts_with("//")||reference.starts_with("twilight-media://image/native-"){self.artwork.as_ref()?.observe(reference,size).map(|s|s.to_string())}else{Some(reference.into())}
    }
    /// A provider card's picture for something drawn large. Providers name a thumbnail next to
    /// the full picture (NetEase's is 140 px wide), and that one only does for rows.
    pub fn picture(&self, dto: &serde_json::Value, size: twilight_core::ArtworkSize) -> Option<String> {
        let origin = self.provider_reference(dto, &["cover", "coverSource", "coverUrl", "picUrl", "coverSmallSource", "coverSmall"])?;
        if size == twilight_core::ArtworkSize::Scene { self.display(&largest(&origin), size) } else { self.display(&origin, size) }
    }
    pub fn playback_cover(&self, track: Option<&TrackRecord>, dto: Option<&serde_json::Value>, size: twilight_core::ArtworkSize) -> Option<String> {
        self.playback_cover_with(track, dto, |v| self.display(v, size))
    }

    pub(crate) fn current_cover(&self, track: Option<&TrackRecord>, dto: Option<&serde_json::Value>) -> (Option<String>, Option<u64>) {
        let mut revision = None;
        let cover = self.playback_cover_with(track, dto, |v| {
            if v.starts_with("https://") || v.starts_with("http://") || v.starts_with("//") || v.starts_with("twilight-media://image/native-") {
                // Sample before observing: a completion racing this lookup must be seen next tick.
                revision.get_or_insert_with(|| self.artwork.as_ref().map_or(0, |art| art.revision()));
            }
            self.display(v, twilight_core::ArtworkSize::Full)
        });
        (cover, revision)
    }

    // SearchCover resolves handles at the displayed row size on each artwork notification.
    // Never store a transient miss (or a remote URL) as the cached queue thumbnail.
    fn queue_cover(&self, track: Option<&TrackRecord>, dto: Option<&serde_json::Value>) -> Option<String> {
        self.playback_cover_with(track, dto, |v| {
            if v.starts_with("https://") || v.starts_with("http://") || v.starts_with("//") {
                self.artwork.as_ref()?.grant(v)
            } else {
                Some(v.to_owned())
            }
        })
    }

    // Prefer an already drawable fallback. If all candidates are cold, keep the
    // granted reference so a late cover doesn't require re-reading playlist SQL.
    fn playlist_cover(&self, track: Option<&TrackRecord>, dto: &serde_json::Value) -> Option<String> {
        let mut pending = None;
        let ready = self.playback_cover_with(track, Some(dto), |v| {
            let uri = self.display(v, twilight_core::ArtworkSize::Row);
            if uri.is_none() && pending.is_none() {
                pending = if v.starts_with("twilight-media://image/native-") {
                    Some(v.to_owned())
                } else {
                    self.artwork.as_ref()?.grant(v)
                };
            }
            uri
        });
        ready.or(pending)
    }

    fn playback_cover_with(&self, track: Option<&TrackRecord>, dto: Option<&serde_json::Value>, mut display: impl FnMut(&str) -> Option<String>) -> Option<String> {
        if let Some(t) = track {
            for (raw, local_path) in [(t.cover_ref.as_deref(), t.source == "local"), (t.cover_source.as_deref(), false)] {
                let Some(v) = raw.map(str::trim).filter(|s| !s.is_empty()) else { continue };
                let uri = if v.starts_with("http://") || v.starts_with("https://") || v.starts_with("//")
                    || v.starts_with("twilight-media://image/native-") || v.starts_with("data:image/") {
                    display(v)
                } else if local_path {
                    self.resolve(Some(v)).or_else(|| self.search_cover(v))
                } else if v.starts_with("cover://") {
                    self.search_cover(v)
                } else {
                    // Imported online rows can name an image in a managed cache, but cannot
                    // authorize reading a different file for the system media session.
                    let path = std::path::Path::new(v);
                    let name = if path.is_absolute() {
                        self.roots.iter().find_map(|root| path.strip_prefix(root).ok()).and_then(|p| p.to_str())
                    } else { Some(v) };
                    name.and_then(|n| self.cached_image_name(n))
                };
                if uri.is_some() { return uri; }
            }
        }
        let reference = self.provider_reference(dto?, &["coverSource","cover","coverUrl","picUrl"])?;
        display(&reference)
    }

    pub fn search_cover(&self, handle: &str) -> Option<String> {
        let name = handle.strip_prefix("cover://")?.split(['?', '#']).next()?;
        self.cached_image_name(name)
    }

    fn cached_image_name(&self, name: &str) -> Option<String> {
        if name.contains(['/', '\\', ':'])
            || !matches!(
                std::path::Path::new(name)
                    .extension()?
                    .to_str()?
                    .to_ascii_lowercase()
                    .as_str(),
                "jpg" | "jpeg" | "gif" | "webp" | "png"
            )
        {
            return None;
        }
        self.resolve(Some(name))
    }

    pub fn track(&self, track: &TrackRecord) -> LibraryTrackItem {
        Self::track_with_cover(track, self.resolve(track.cover_ref.as_deref()))
    }

    fn track_with_cover(track: &TrackRecord, cover_url: Option<String>) -> LibraryTrackItem {
        LibraryTrackItem {
            local_artist_links: track.local_artist_links.clone(),
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_sec: track.duration,
            cover_url,
            explicit: false,
            rating: (track.rating_steps.unwrap_or(0).clamp(0, 10) / 2) as u8,
            rating_steps: track
                .rating_steps
                .filter(|steps| (1..=10).contains(steps))
                .map(|steps| steps as u8),
            format_badge: format_badge(&track.file_name, &track.codec),
            version_label: (!track.recording_version_hint.is_empty())
                .then(|| track.recording_version_hint.clone()),
            metadata_match_label: None,
            sample_rate_hz: track.sample_rate,
            bit_depth: track.bits_per_sample,
        }
    }
}

pub fn row_source(
    view: Arc<Mutex<LibraryView>>,
    covers: CoverResolver,
) -> anyhow::Result<LibraryRowsSource> {
    collection_row_source(view, covers, false)
}

/// Album credits are names and may intentionally address an empty artist page (for example 群星).
pub fn artist_named(runtime: &TwilightRuntime, name: &str) -> anyhow::Result<ArtistProfileModel> {
    let found = runtime.app().db().read(|connection| {
        let mut statement=connection.prepare_cached("SELECT artist_key,name,album_count,track_count FROM artists WHERE name=?1")?;
        let mut rows=statement.query([name])?;
        let Some(row)=rows.next()? else{return Ok(None)};
        Ok(Some(ArtistProfileModel { id:row.get(0)?, name:row.get(1)?,album_count:row.get::<_,i64>(2)? as usize,
            track_count:row.get::<_,i64>(3)? as usize,aliases:Vec::new(),cover_url:None,bio:String::new() }))
    })?;
    Ok(found.unwrap_or_else(|| ArtistProfileModel {
        id:format!("artist:{}",twilight_core::twilight_db::search::normalize_search_text(name)),name:name.into(),
        album_count:0,track_count:0,aliases:Vec::new(),cover_url:None,bio:String::new(),
    }))
}
pub fn collection_row_source(
    view: Arc<Mutex<LibraryView>>,
    covers: CoverResolver,
    detailed_quality: bool,
) -> anyhow::Result<LibraryRowsSource> {
    let total = view
        .lock()
        .map_err(|_| anyhow::anyhow!("曲库视图不可用"))?
        .total();
    let sample = detailed_quality.then(|| Arc::new(Mutex::new(twilight_pages::local_pages::LibrarySampleWindow::default())));
    let read_db = move |range| {
        view.lock()
            .map_err(|_| RowsReadError::Failed("曲库视图不可用".into()))?
            .rows(range)
            .map_err(|error| match error {
                twilight_core::twilight_db::DbError::StaleRevision { .. } => RowsReadError::Stale,
                _ => RowsReadError::Failed(format!("读取曲库失败：{error}")),
            })
    };
    let read_render: Option<twilight_pages::local_pages::LibraryRenderRead> = detailed_quality.then(|| {
        let read_db = read_db.clone();
        let covers = covers.clone();
        Arc::new(move |range: std::ops::Range<usize>| {
            use twilight_pages::local_pages::LibrarySampleWindow;
            let page = twilight_core::twilight_db::library::LIBRARY_PAGE_SIZE;
            let loaded = (range.start / page * page)..range.end.div_ceil(page).saturating_mul(page).min(total);
            let rows = read_db(loaded.clone())?;
            let mut sample = LibrarySampleWindow { range: loaded, ..Default::default() };
            for (_, track) in &rows {
                if !sample.genres.contains(&track.genre) {
                    sample.genres.push(track.genre.clone());
                }
            }
            sample.quality_label = rows.iter().find_map(|(_, track)| {
                        let format = format_badge(&track.file_name, &track.codec);
                        let label=twilight_core::twilight_db::album_view::quality_label(&format,track.sample_rate,track.bits_per_sample);
                        if !label.is_empty() { return Some(label); }
                        let extension=std::path::Path::new(&track.file_name).extension()?.to_str()?.trim().to_ascii_uppercase();
                        (!extension.is_empty()&&extension.len()<=5).then_some(extension)
            });
            let projected = rows.into_iter()
                .filter(|(index, _)| range.contains(index))
                .map(|(index, track)| (index, covers.track(&track)))
                .collect();
            Ok((projected, sample))
        }) as twilight_pages::local_pages::LibraryRenderRead
    });
    let publish_sample = sample.clone();
    let album_read = read_render.clone();
    Ok(LibraryRowsSource {
        total,
        sample,
        read_render,
        read: Arc::new(move |range| {
            if let (Some(sample), Some(album_read)) = (&publish_sample, &album_read) {
                let (rows, facts) = album_read(range)?;
                *sample.lock().map_err(|_| RowsReadError::Failed("专辑窗口不可用".into()))? = facts;
                return Ok(rows);
            }
            Ok(read_db(range)?.into_iter()
                .map(|(index, track)| (index, covers.track(&track)))
                .collect())
        }),
    })
}

pub fn playlist_row_source(
    db: twilight_core::twilight_db::TwilightDb,
    view: Arc<twilight_core::twilight_db::playlist_view::PlaylistSnapshot>,
    covers: CoverResolver,
) -> LibraryRowsSource {
    LibraryRowsSource {
        total: view.entry_ids.len(),
        sample: None,
        read_render: None,
        read: Arc::new(move |range| {
            twilight_core::twilight_db::playlist_view::read_playlist_rows_with_payload(&db, &view, range)
                .map_err(|error| match error {
                    twilight_core::twilight_db::DbError::StaleRevision { .. } => {
                        RowsReadError::Stale
                    }
                    _ => RowsReadError::Failed(format!("读取歌单失败：{error}")),
                })?
                .into_iter()
                .map(|(index, row, payload)| {
                    let track = if let Some(track) = &row.track {
                        let data = twilight_core::twilight_db::music_search::track_data_with_payload(
                            track,
                            payload.as_deref(),
                        )
                        .map_err(|error| RowsReadError::Failed(error.to_string()))?;
                        let cover = covers.playlist_cover(Some(track), &data);
                        let mut item = CoverResolver::track_with_cover(track, cover);
                        if let Some(provider)=data["metadataMatch"]["providerId"].as_str() {
                            item.metadata_match_label=Some(format!("已匹配 {provider} · {}",if data["metadataMatch"]["confidence"]=="high" {"高置信度"}else{"中置信度"}));
                        }
                        item.version_label=None;
                        item
                    } else {
                        let snapshot =
                            twilight_core::twilight_db::playlist_view::snapshot_metadata(&row)
                                .map_err(|error| RowsReadError::Failed(error.to_string()))?;
                        let text = |key: &str| {
                            snapshot
                                .get(key)
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_owned()
                        };
                        let title = text("title");
                        LibraryTrackItem {
                            local_artist_links: Vec::new(),
                            id: row.item.track_id.clone(),
                            title: if title.is_empty() {
                                row.item.track_id.clone()
                            } else {
                                title
                            },
                            artist: text("artist"),
                            album: text("album"),
                            duration_sec: snapshot
                                .get("duration")
                                .and_then(|v| v.as_f64())
                                .unwrap_or_default(),
                            cover_url: covers.playlist_cover(None, &snapshot),
                            explicit: false,
                            rating: 0,
                            rating_steps: None,
                            format_badge: if text("format").is_empty() { text("codec") } else { text("format") },
                            version_label: (!matches!(row.item.source.as_str(), "local" | "")).then(|| row.item.source.clone()),
                            metadata_match_label: None,
                            sample_rate_hz: snapshot.get("sampleRate").and_then(|v| v.as_i64()),
                            bit_depth: snapshot.get("bitDepth").and_then(|v| v.as_i64()),
                        }
                    };
                    Ok((index, track))
                })
                .collect()
        }),
    }
}

pub fn collection_grid(
    runtime: &TwilightRuntime,
    kind: twilight_core::twilight_db::collection_view::Kind,
    state: twilight_core::twilight_db::collection_view::State,
    search: String,
) -> anyhow::Result<twilight_pages::local_pages::CollectionGridModel> {
    use twilight_core::twilight_db::collection_view::{self, Kind};
    use twilight_core::twilight_db::album_browse::collection_artwork::Picture;
    let (token, mut pictures) = runtime.app().album_browser().collection_artwork(kind)?;
    let snap = collection_view::query(runtime.app().db(), kind, &state, &search,
        &runtime.app().settings().snapshot().genre_separators)?;
    let covers = CoverResolver::new(runtime);
    let mut model = twilight_pages::local_pages::CollectionGridModel {
        kind, state, search, albums: Vec::new(), artists: Vec::new(), genres: snap.genres,
        loading: false, error: None, letter_offsets: None,
        artwork: Default::default(), artwork_token: Some(token),
    };
    let mut letter_offsets = [None; 26];
    for (index, item) in snap.items.into_iter().enumerate() {
        let s = item.summary;
        let mut cover_url = covers.resolve(s.cover_ref.as_deref());
        match pictures.remove(&s.key) {
            Some(Picture::Personal(image)) => cover_url = Some(image.data_url().to_owned()),
            Some(Picture::Hidden) => cover_url = None,
            Some(Picture::Provider(url)) if kind == Kind::Artists || cover_url.is_none() => {
                if let Some(cover) = twilight_core::hub::CollectionCover::new(&url) {
                    model.artwork.insert(s.key.clone(), cover);
                }
            }
            _ => {}
        }
        let letter = twilight_core::twilight_db::pinyin::collection_index_letter(&s.name);
        if letter.is_ascii_uppercase() {
            letter_offsets[(letter as u8 - b'A') as usize].get_or_insert(index);
        }
        match kind {
            Kind::Albums => model.albums.push(AlbumSummaryItem { compilation: false,
                id: s.key, title: s.name, artist: s.subtitle, release_date: item.release_date,
                track_count: s.track_count.max(0) as usize, cover_url,
                genre: None, rating: 0,
            }),
            Kind::Artists => model.artists.push(ArtistProfileModel {
                id: s.key, name: s.name, aliases: Vec::new(), bio: String::new(),
                cover_url, album_count: s.album_count.max(0) as usize,
                track_count: s.track_count.max(0) as usize,
            }),
        }
    }
    model.letter_offsets = Some(letter_offsets);
    Ok(model)
}

pub fn populate_library(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    populate_library_overview(runtime, model)?;
    populate_analytics(runtime, model)?;
    crate::app_controller::local_actions_controller::populate_curation(runtime, model)?;
    crate::app_controller::local_actions_controller::populate_maintenance(runtime, model)
}

/// The shared summary surfaces. Route-specific analytics and maintenance
/// have their own refresh paths and need not run on every scan or rating.
pub(crate) fn populate_library_overview(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    let covers = CoverResolver::new(runtime);
    let overview = query_library_overview(
        runtime.app().db(),
        &LibraryQuery::default(),
        model.recent_scope == twilight_core::RecentScope::Device,
    )?;
    model.catalog_view = twilight_core::twilight_db::album_view::AlbumViewState::read_catalog(runtime.app().db())?;
    model.catalog_removed_count=runtime.app().db().read(|c|Ok(c.query_row("SELECT COUNT(*) FROM library_exclusions",[],|r|r.get(0))?))?;
    model.total_library_tracks = overview.total;
    model.total_library_duration_sec = overview.total_duration;
    model.content_revision = overview.library_revision.max(0) as u64;
    model.tracks = overview.tracks.iter().map(|track| covers.track(track)).collect();
    model.added_tracks = overview.added_tracks.iter().map(|track| covers.track(track)).collect();
    let settings = runtime.app().settings().snapshot();
    model.genre_cover_pool = twilight_core::twilight_db::library::recent_genre_cover_references(
        runtime.app().db(), 120,
    )?.iter()
        .map(|reference| covers.resolve(reference.as_deref()))
        .collect();
    model.genres = twilight_core::twilight_db::library::genre_collections(
        runtime.app().db(), &settings.genre_separators,
    )?.into_iter().map(|(item, added_at)| GenreSummaryItem {
        name: item.name,
        track_count: item.track_count.max(0) as usize,
        album_count: item.album_count.max(0) as usize,
        added_at,
        cover_url: covers.resolve(item.cover_ref.as_deref()),
    }).collect();
    // Live album and artist pages load their own collection grid on demand.
    model.albums.clear();
    model.artists.clear();
    model.home_shelves=home_shelves::reported(runtime);
    if let Some(recent) = overview.device_recent {
        model.recent_tracks = recent.iter().map(|track| covers.track(track)).collect();
    } else {
        populate_recent(runtime, model)?;
    }
    populate_playlists(runtime, model)
}

fn resolve_analytics_cover(
    covers: &CoverResolver,
    cover: Option<&str>,
    cover_source: Option<&str>,
    snapshot_json: Option<&str>,
) -> Option<String> {
    let snap = snapshot_json.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
    covers
        .playback_cover(None, snap.as_ref(), twilight_core::ArtworkSize::Row)
        .or_else(|| cover.and_then(|c| covers.resolve(Some(c))))
        .or_else(|| cover_source.and_then(|cs| covers.display(cs, twilight_core::ArtworkSize::Row)))
}

pub fn populate_recent(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    let covers = CoverResolver::new(runtime);
    match model.recent_scope {
        twilight_core::RecentScope::Device => {
            model.recent_tracks = query_device_recent(runtime.app().db())?
                .iter()
                .map(|track| covers.track(track))
                .collect();
        }
        twilight_core::RecentScope::All => {
            let db = runtime.app().db();
            let projected = runtime.app().stats().recent_tracks_projected(100)?;
            model.recent_tracks = projected
                .into_iter()
                .map(|proj| {
                    if proj.source == "local"
                        && let Some(tid) = proj.resolved_track_id.as_deref()
                        && let Ok(Some(local_tr)) = get_track_by_id(db, tid)
                    {
                        return covers.track(&local_tr);
                    }
                    let snap_val = proj
                        .snapshot_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
                    let album = snap_val
                        .as_ref()
                        .and_then(|v| v.get("album").and_then(|s| s.as_str()))
                        .unwrap_or_default()
                        .to_string();
                    let sample_rate_hz = snap_val
                        .as_ref()
                        .and_then(|v| v.get("sampleRate").and_then(|n| n.as_i64()));
                    let bit_depth = snap_val
                        .as_ref()
                        .and_then(|v| v.get("bitDepth").and_then(|n| n.as_i64()));
                    let cover_url = resolve_analytics_cover(
                        &covers,
                        proj.record.cover.as_deref(),
                        proj.record.cover_source.as_deref(),
                        proj.snapshot_json.as_deref(),
                    );
                    LibraryTrackItem {
                        id: proj
                            .resolved_track_id
                            .unwrap_or_else(|| proj.record.stat_key.clone()),
                        title: proj.record.title,
                        artist: proj.record.artist,
                        album,
                        duration_sec: proj.duration_sec,
                        cover_url,
                        format_badge: proj.format,
                        sample_rate_hz,
                        bit_depth,
                        ..Default::default()
                    }
                })
                .collect();
        }
    }
    Ok(())
}

/// Resolves the UTC anchor timestamp (ms) for ListeningAnalytics, honoring deterministic
/// `TWILIGHT_GPUI_VISUAL_DATE` ONLY under an explicitly isolated test profile (`TWILIGHT_GPUI_PROFILE`).
pub fn resolve_analytics_anchor_ms(
    test_profile: bool,
    visual_date_rfc3339: Option<&str>,
    fallback_now_ms: i64,
) -> i64 {
    if test_profile
        && let Some(raw) = visual_date_rfc3339
        && let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw.trim())
    {
        return dt.timestamp_millis();
    }
    fallback_now_ms
}

pub fn current_analytics_anchor_ms() -> i64 {
    let fallback = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let test_profile = std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some();
    let visual = std::env::var("TWILIGHT_GPUI_VISUAL_DATE").ok();
    resolve_analytics_anchor_ms(test_profile, visual.as_deref(), fallback)
}

pub fn parse_day_key_ymd(day_key: &str) -> (i32, u32, u32) {
    let mut parts = day_key.split('-');
    let year = parts
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(1970);
    let month = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    let day = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    (year, month, day)
}

/// Builds the live `audit.analytics` JSON payload from `AnalyticsV2Model` & legacy summary.
/// Never hardcodes calendar dates; derives dynamic UTC year/date from live/anchor clock.
pub fn build_analytics_audit_json(
    v2: &AnalyticsV2Model,
    legacy: &ListeningAnalyticsModel,
) -> serde_json::Value {
    let (year, month, day, today_key) = if !v2.today_key.is_empty() {
        (v2.utc_year, v2.utc_month, v2.utc_day, v2.today_key.clone())
    } else {
        let key = utc_day_key_from_epoch_ms(current_analytics_anchor_ms());
        let (y, m, d) = parse_day_key_ymd(&key);
        (y, m, d, key)
    };
    let display_year = year.to_string();
    let display_date = format!("{month:02} / {day:02}");
    let total_plays = if v2.total_plays > 0 {
        v2.total_plays
    } else {
        legacy.total_plays
    };
    let total_seconds = if v2.total_seconds > 0.0 {
        v2.total_seconds
    } else {
        (legacy.total_minutes as f64) * 60.0
    };
    let distinct_tracks = v2.distinct_tracks.max(legacy.distinct_tracks);
    let hourly = if v2.rhythm_hourly.len() == 24 {
        v2.rhythm_hourly.clone()
    } else {
        vec![0.0; 24]
    };
    let weekday = if v2.rhythm_weekday.len() == 7 {
        v2.rhythm_weekday.clone()
    } else {
        vec![0.0; 7]
    };

    serde_json::json!({
        "displayYear": display_year,
        "displayDate": display_date,
        "todayKey": today_key,
        "totalPlays": total_plays,
        "totalSeconds": total_seconds,
        "distinctTracks": distinct_tracks,
        "rankedTracksCount": v2.ranked_tracks.len(),
        "rankedArtistsCount": v2.ranked_artists.len(),
        "rhythmRangeDays": v2.rhythm_range_days,
        "footprint": {
            "todayKey": today_key,
            "activeDays": v2.footprint_active_days,
            "longestStreak": v2.footprint_longest_streak,
            "bestDay": v2.footprint_best_day,
            "daysCount": v2.footprint_days.len(),
            "days": v2.footprint_days,
        },
        "rhythm": {
            "rangeDays": v2.rhythm_range_days,
            "totalSeconds": v2.rhythm_summary.as_ref().map(|s| s.total_seconds).unwrap_or(0.0),
            "activeDays": v2.rhythm_summary.as_ref().map(|s| s.active_days).unwrap_or(0),
            "longestStreak": v2.rhythm_summary.as_ref().map(|s| s.longest_streak).unwrap_or(0),
            "hourly": hourly,
            "weekday": weekday,
        },
    })
}

/// Projects raw JSON charts returned by `TwilightRuntime::ncm_toplists` into `OnlineHome` cards.
pub fn project_ncm_toplists(
    raw_charts: &[serde_json::Value],
    covers: Option<&CoverResolver>,
) -> Vec<NcmToplistCard> {
    const FEATURED_IDS: [&str; 4] = ["19723756", "3779629", "2884035", "3778678"];
    let mut indexed: Vec<(usize, NcmToplistCard)> = raw_charts
        .iter()
        .enumerate()
        .filter_map(|(orig_idx, v)| {
            let id = v["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| v["id"].as_i64().map(|n| n.to_string()))
                .or_else(|| v["id"].as_u64().map(|n| n.to_string()))?;
            let name = v["name"]
                .as_str()
                .or_else(|| v["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("热门榜单")
                .to_string();
            let cover_origin = if let Some(resolver) = covers {
                resolver.provider_reference(
                    v,
                    &[
                        "coverSmallSource",
                        "coverSmall",
                        "coverSource",
                        "cover",
                        "coverUrl",
                        "coverImgUrl",
                        "picUrl",
                    ],
                )
            } else {
                [
                    "coverSmallSource",
                    "coverSmall",
                    "coverSource",
                    "cover",
                    "coverUrl",
                    "coverImgUrl",
                    "picUrl",
                ]
                .into_iter()
                .filter_map(|k| v[k].as_str().map(str::trim))
                .find(|s| !s.is_empty())
                .map(str::to_owned)
            };
            let cover_url = if let Some(resolver) = covers {
                cover_origin
                    .as_deref()
                    .and_then(|origin| resolver.display(origin, twilight_core::ArtworkSize::Grid))
            } else {
                cover_origin.clone()
            };
            let update_frequency = v["updateFrequency"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    v["updatedAt"]
                        .as_i64()
                        .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
                        .map(|dt| format!("{}月{}日更新", dt.month(), dt.day()))
                })
                .unwrap_or_default();
            let track_count = v["trackCount"]
                .as_u64()
                .or_else(|| v["track_count"].as_u64())
                .unwrap_or(0) as usize;
            let preview_arr = v["previewTracks"]
                .as_array()
                .or_else(|| v["tracks"].as_array());
            let tracks_preview: Vec<(String, String)> = preview_arr
                .map(|arr| {
                    arr.iter()
                        .take(3)
                        .filter_map(|t| {
                            let title = t["title"]
                                .as_str()
                                .or_else(|| t["first"].as_str())
                                .or_else(|| t["name"].as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())?
                                .to_string();
                            let artist = t["artist"]
                                .as_str()
                                .or_else(|| t["second"].as_str())
                                .or_else(|| t["ar"][0]["name"].as_str())
                                .map(str::trim)
                                .unwrap_or_default()
                                .to_string();
                            Some((title, artist))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let rank = FEATURED_IDS
                .iter()
                .position(|fid| *fid == id)
                .unwrap_or(if v["featured"] == true { 4 } else { 5 + orig_idx });
            Some((
                rank,
                NcmToplistCard {
                    id,
                    name,
                    cover_url,
                    cover_origin,
                    update_frequency,
                    track_count,
                    tracks_preview,
                },
            ))
        })
        .collect();
    indexed.sort_by_key(|(rank, _)| *rank);
    indexed.into_iter().take(16).map(|(_, card)| card).collect()
}

/// Re-resolves cold-cache `NcmToplistCard::cover_url` values from their stored `cover_origin`
/// whenever `ArtworkBroker::revision()` advances after background cover downloads finish.
pub fn refresh_ncm_toplist_covers(
    runtime: &TwilightRuntime,
    cards: &mut [NcmToplistCard],
) -> bool {
    if cards.is_empty() {
        return false;
    }
    let covers = CoverResolver::new(runtime);
    let mut changed = false;
    for card in cards.iter_mut() {
        if card.cover_url.is_none()
            && let Some(origin) = card.cover_origin.as_deref()
            && let Some(url) = covers.display(origin, twilight_core::ArtworkSize::Grid)
        {
            card.cover_url = Some(url);
            changed = true;
        }
    }
    changed
}

pub fn populate_analytics(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    let now_ms = current_analytics_anchor_ms();
    let today_key = utc_day_key_from_epoch_ms(now_ms);
    let (utc_year, utc_month, utc_day) = parse_day_key_ymd(&today_key);

    let selected_range = match model.analytics_v2.rhythm_range_days {
        0 => 0,
        7 => 7,
        90 => 90,
        _ => 30,
    };
    let rhythm_days = if selected_range == 0 { 365 } else { selected_range };
    let stats = runtime.app().stats();
    let covers = CoverResolver::new(runtime);
    let recorded = stats.recorded_summary()?;
    let rhythm_summary = stats.analytics_summary(&today_key, rhythm_days)?;
    let footprint_summary = stats.analytics_summary(&today_key, 365)?;
    let mut rhythm_weekday = vec![0.0_f64; 7];
    for d in &rhythm_summary.days {
        if d.seconds.is_finite()
            && d.seconds > 0.0
            && let Ok(nd) = NaiveDate::parse_from_str(&d.day_key, "%Y-%m-%d")
        {
            let dow = nd.weekday().num_days_from_monday() as usize;
            if dow < 7 {
                rhythm_weekday[dow] += d.seconds;
            }
        }
    }
    let rhythm_hourly: Vec<f64> = runtime
        .app()
        .db()
        .read(|conn| {
            let mut buckets = vec![0.0_f64; 24];
            let mut stmt = conn.prepare_cached(
                "SELECT last_played_at, seconds FROM listening_track_stats WHERE last_played_at > 0 AND seconds > 0.0",
            )?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))? {
                let (played_at_ms, secs) = row?;
                if secs.is_finite() && secs > 0.0 {
                    let hour = ((played_at_ms / 1000).rem_euclid(86_400) / 3600) as usize;
                    if hour < 24 {
                        buckets[hour] += secs;
                    }
                }
            }
            Ok(buckets)
        })
        .unwrap_or_else(|_| vec![0.0; 24]);
    let sort_by_plays = model.analytics_v2.rankings_sort == AnalyticsRankingsSort::Plays;
    let ranked_tracks_proj = stats.ranked_tracks_projected(sort_by_plays, 10)?;
    let most_listened_top1 = stats.ranked_tracks_projected(false, 1)?;
    let ranked_artists_proj = stats.top_artists_projected(10)?;

    let to_track_item = |p: twilight_core::ListeningTrackProjection| AnalyticsTrackItem {
        stat_key: p.record.stat_key,
        resolved_track_id: p.resolved_track_id,
        title: p.record.title,
        artist: p.record.artist,
        cover_url: resolve_analytics_cover(
            &covers,
            p.record.cover.as_deref(),
            p.record.cover_source.as_deref(),
            p.snapshot_json.as_deref(),
        ),
        seconds: p.record.seconds,
        plays: p.record.plays,
    };

    let favorite_track = most_listened_top1.into_iter().next().map(to_track_item);
    let ranked_tracks: Vec<AnalyticsTrackItem> =
        ranked_tracks_proj.into_iter().map(to_track_item).collect();
    let ranked_artists: Vec<AnalyticsArtistItem> = ranked_artists_proj
        .into_iter()
        .map(|a| AnalyticsArtistItem {
            id: a.record.id,
            name: a.record.name,
            local_artist_key: a.local_artist_key,
            provider_id: a.provider_id,
            cover_url: resolve_analytics_cover(
                &covers,
                a.record.cover.as_deref(),
                a.record.cover_source.as_deref(),
                None,
            ),
            track_count: a.record.track_count,
            plays: a.record.plays,
            seconds: a.record.seconds,
        })
        .collect();
    let formats: Vec<AnalyticsFormatItem> = recorded
        .formats
        .into_iter()
        .map(|f| AnalyticsFormatItem {
            key: f.key,
            label: f.label,
            count: f.count,
            percent: f.percent,
        })
        .collect();

    model.analytics.total_plays = recorded.plays.max(0) as u64;
    model.analytics.total_minutes = (recorded.seconds / 60.0).round().max(0.0) as u64;
    model.analytics.distinct_tracks = recorded.track_count;
    model.analytics.streak_days = footprint_summary.longest_streak;
    model.analytics.range_label = if selected_range == 0 {
        "全部记录".to_string()
    } else {
        format!("最近 {rhythm_days} 天")
    };
    model.analytics.top_artists = ranked_artists
        .iter()
        .map(|a| (a.name.clone(), a.plays.max(0) as u64))
        .collect();
    model.analytics.top_tracks = ranked_tracks
        .iter()
        .map(|t| (t.title.clone(), t.plays.max(0) as u64))
        .collect();
    model.analytics.daily_activity_minutes = rhythm_summary
        .days
        .iter()
        .map(|d| (d.day_key.clone(), (d.seconds / 60.0).round().max(0.0) as u64))
        .collect();

    model.analytics_v2.utc_year = utc_year;
    model.analytics_v2.utc_month = utc_month;
    model.analytics_v2.utc_day = utc_day;
    model.analytics_v2.today_key = today_key;
    model.analytics_v2.total_seconds = recorded.seconds;
    model.analytics_v2.total_plays = recorded.plays.max(0) as u64;
    model.analytics_v2.distinct_tracks = recorded.track_count;
    model.analytics_v2.favorite_track = favorite_track;
    model.analytics_v2.formats = formats;
    model.analytics_v2.rhythm_range_days = selected_range;
    model.analytics_v2.rhythm_summary = Some(rhythm_summary);
    model.analytics_v2.rhythm_hourly = rhythm_hourly;
    model.analytics_v2.rhythm_weekday = rhythm_weekday;
    model.analytics_v2.footprint_days = footprint_summary.days;
    model.analytics_v2.footprint_active_days = footprint_summary.active_days;
    model.analytics_v2.footprint_longest_streak = footprint_summary.longest_streak;
    model.analytics_v2.footprint_best_day = footprint_summary.best_day;
    model.analytics_v2.ranked_tracks = ranked_tracks;
    model.analytics_v2.ranked_artists = ranked_artists;
    Ok(())
}

/// Read the saved shelf on entry, including edits made from a streaming provider or queue.
pub fn populate_playlists(runtime: &TwilightRuntime, model: &mut LocalPagesViewModel) -> anyhow::Result<()> {
    let covers = CoverResolver::new(runtime);
    let mut playlists = list_playlists(runtime.app().db())?;
    playlists.sort_by_cached_key(|playlist| {
        let metadata: serde_json::Value =
            serde_json::from_str(&playlist.metadata_json).unwrap_or_default();
        (
            metadata["pinnedAt"].as_str().unwrap_or("").is_empty(),
            metadata["shelfOrder"].as_i64().unwrap_or(i64::MAX),
            std::cmp::Reverse(metadata["pinnedAt"].as_str().unwrap_or("").to_owned()),
            std::cmp::Reverse(playlist.updated_at),
            playlist.id.clone(),
        )
    });
    model.playlist_migration_conflicts =
        twilight_core::twilight_db::playlist_migration::conflicts(runtime.app().db())?.len();
    model.playlist_migration_replacements =
        twilight_core::twilight_db::playlist_migration::replacements(runtime.app().db())?.len();
    model.playlist_migration_error = runtime.app().last_legacy_sync_error();
    model.playlists=playlists.into_iter().map(|playlist|{
        let metadata:serde_json::Value=serde_json::from_str(&playlist.metadata_json).unwrap_or_default();
        let cover_url=playlist.cover_ref.as_deref().and_then(|source|{
            if source.starts_with("https://") || source.starts_with("http://") || source.starts_with("//"){runtime.artwork().grant(source)}
            else if source.starts_with("twilight-media://image/native-"){Some(source.to_owned())}
            else{covers.resolve(Some(source))}
        });
        PlaylistCardItem{
            external_source_label:(playlist.kind=="imported").then(||metadata["imported"]["source"]["label"].as_str().unwrap_or("").into()),
            pinned:metadata["pinnedAt"].as_str().is_some_and(|t|!t.is_empty()),
            id:playlist.id,title:playlist.name,track_count:playlist.item_count.max(0)as usize,
            is_aggregate:playlist.kind=="aggregate",rule_summary:playlist.aggregate_rule_json,cover_url,
        }
    }).collect();
    Ok(())
}

pub fn artist_identities(
    runtime: &TwilightRuntime,
    mut model: twilight_pages::artist_identity::ArtistIdentityModel,
) -> anyhow::Result<twilight_pages::artist_identity::ArtistIdentityModel> {
    use twilight_core::twilight_db::{
        catalog::{self, CatalogContext, CatalogKind, CatalogQuery},
        music_identity,
    };
    let db = runtime.app().db();
    let mut query = CatalogQuery::new(CatalogKind::Artist);
    query.source = Some("local".into());
    query.artist_name = Some(model.title.clone());
    query.context = Some(CatalogContext::Collection {
        collection: "artists".into(),
        id: model.artist_id.clone(),
    });
    query.limit = 6;
    let first = catalog::query(db, &query)?;
    model.exact = first.total > 0;
    if !model.exact {
        query.artist_name = None;
    }
    query.offset = model.offset;
    let mut page = catalog::query(db, &query)?;
    if page.total > 0 && page.offset >= page.total {
        query.offset = 0;
        page = catalog::query(db, &query)?;
    }
    model.offset = page.offset;
    model.total = page.total;
    model.entries.clear();
    for entity in page.items {
        let source = catalog::sources(db, &entity.id, Some(page.revision), 0, 1)?
            .items
            .into_iter()
            .next();
        let sample = source
            .as_ref()
            .map(|s| {
                [
                    s.track["title"].as_str().unwrap_or(""),
                    s.track["album"].as_str().unwrap_or(""),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
            })
            .unwrap_or_default();
        model
            .entries
            .push(twilight_pages::artist_identity::ArtistIdentityEntry {
                identity: music_identity::detail(db, &entity.id)?,
                id: entity.id,
                title: entity.title,
                sample,
            });
    }
    if model
        .selected
        .as_ref()
        .is_some_and(|id| !model.entries.iter().any(|e| &e.id == id))
    {
        model.selected = None;
    }
    if model.selected.is_none() && model.total == 1 {
        model.selected = model.entries.first().map(|e| e.id.clone());
    }
    let stamp = db.read(|c| Ok(c.query_row("SELECT (SELECT revision FROM browse_revisions WHERE scope='library'),(SELECT revision FROM browse_revisions WHERE scope='catalog'),(SELECT revision FROM browse_revisions WHERE scope='metadata'),(SELECT revision FROM browse_revisions WHERE scope='ratings'),(SELECT revision FROM browse_revisions WHERE scope='preferences')", [], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))?))?;
    if let Some(entry) = model.entries.iter().find(|e| Some(&e.id) == model.selected.as_ref()) {
        use twilight_pages::album_rating::{ReleaseModel, ReleaseTab};
        if model.review.scope_entity != entry.id {
            model.review = ReleaseModel { generation: model.request, tab: ReleaseTab::Curation, scope_entity: entry.id.clone(), ..Default::default() };
            model.stamp = None;
        }
        let ed = &mut model.review.identity_editor;
        if model.stamp.is_some_and(|old| old != stamp) {
            let changed_preview = ed.preview.as_ref().is_some_and(|p| music_identity::review::preview(db, &p.request).map_or(true, |now| now != **p));
            if changed_preview || ed.detaching {
                ed.close_comparison();
                ed.invalid = true;
                ed.message = "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。".into();
            }
        }
        ed.entity = entry.id.clone();
        ed.personal_stamp = Some(music_identity::review::personal_stamp(db)?);
        model.review.identity = Some(entry.identity.clone());
        let mut candidates = music_identity::candidates(db, &entry.id, Some(ed.filter()), ed.offset, 6)?;
        if ed.offset > 0 && ed.offset >= candidates.total {
            ed.offset = 0;
            candidates = music_identity::candidates(db, &entry.id, Some(ed.filter()), 0, 6)?;
        }
        model.candidate_offset = ed.offset;
        model.candidates = Some(candidates.clone());
        model.review.candidates = Some(candidates);
        if let Some(history) = &model.review.history {
            let history = music_identity::history(db, &entry.id, history.offset, 6)?;
            model.history_offset = history.offset;
            model.history = Some(history.clone());
            model.review.history = Some(history);
        } else { model.history = None; }
    } else {
        model.review = Default::default();
        model.candidates = None;
        model.history = None;
    }
    model.stamp = Some(stamp);
    model.review.busy = false;
    model.review.identity_editor.saving = false;
    model.pending = false;
    model.error.clear();
    Ok(model)
}

pub fn queue_source(
    runtime: &TwilightRuntime,
    queue_id: String,
    revision: i64,
) -> twilight_shell::drawers::QueueRowsSource {
    let db = runtime.app().db().clone();
    let covers = CoverResolver::new(runtime);
    twilight_shell::drawers::QueueRowsSource {
        read: Arc::new(move |range, _editing| {
            if range.is_empty() {
                return Ok(Vec::new());
            }
            let page = twilight_core::twilight_db::queue::read_queue_page(
                &db,
                &queue_id,
                range.start,
                range.len(),
            )
            .map_err(|error| error.to_string())?;
            if page.queue.revision != revision {
                return Err("队列已变化，正在刷新…".into());
            }
            let rows:Vec<_> = page
                .items
                .into_iter()
                .map(|entry| {
                    let snapshot: Option<serde_json::Value> = entry
                        .snapshot_json
                        .as_deref()
                        .and_then(|text| serde_json::from_str(text).ok());
                    let text = |key: &str| {
                        snapshot
                            .as_ref()
                            .and_then(|value| value.get(key))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string()
                    };
                    let unavailable = entry.track.is_none() && !snapshot.as_ref().is_some_and(|v|v.is_object());
                    twilight_shell::view_model::QueueRowViewModel {
                        unavailable,
                        index: entry.position,
                        queue_entry_id: entry.entry_id,
                        track_id: entry.track_id,
                        title: entry
                            .track
                            .as_ref()
                            .map(|track| track.title.clone())
                            .unwrap_or_else(|| if unavailable { "曲目已从曲库移除".into() } else {text("title")}),
                        artist: entry
                            .track
                            .as_ref()
                            .map(|track| track.artist.clone())
                            .unwrap_or_else(|| if unavailable { "可从队列移除".into() } else {text("artist")}),
                        cover_url: covers.queue_cover(entry.track.as_ref(), snapshot.as_ref()),
                    }
                })
                .collect();
            Ok(rows)
        }),
    }
}

#[cfg(test)]
mod search_cover_tests {
    use super::*;
    #[test]
    fn only_netease_covers_are_asked_for_by_size() {
        let raw = "https://p1.music.126.net/abc==/109.jpg";
        for from in [raw.to_owned(), format!("{raw}?param=600y600")] {
            assert_eq!(largest(&from), format!("{raw}?param=1024y1024"));
        }
        for other in ["https://img.example.com/a.jpg?param=1", "//img.example.com/a.jpg", "twilight-media://image/native-1", "data:image/png;base64,AA?"] {
            assert_eq!(largest(other), other);
        }
    }
    #[test]
    fn large_pictures_skip_the_thumbnail() {
        let resolver = CoverResolver { roots: vec![], artwork: None };
        let full = "data:image/png;base64,FULL";
        let small = "data:image/png;base64,SMALL";
        let size = twilight_core::ArtworkSize::Full;
        assert_eq!(resolver.picture(&serde_json::json!({"cover": full, "coverSmall": small, "coverSmallSource": small}), size).as_deref(), Some(full));
        assert_eq!(resolver.picture(&serde_json::json!({"cover": "", "coverSmall": small}), size).as_deref(), Some(small));
    }
    #[test]
    fn m4a_badges_distinguish_saved_codecs_and_legacy_containers() {
        for (name, codec, expected) in [
            ("song.M4A", "aac", "M4A · AAC"),
            ("song.m4a", "ALAC", "M4A · ALAC"),
            ("song.m4a", "mp4", "M4A"),
            ("song.m4a", "M4A", "M4A"),
            ("song.m4a", "", "M4A"),
            ("song.mp4", "MP4", "MP4"),
            ("song.aac", "AAC", "AAC"),
            ("song.flac", "flac", "FLAC"),
        ] {
            assert_eq!(format_badge(name, codec), expected, "{name}: {codec}");
        }
    }

    #[test]
    fn search_cache_handles_resolve_from_current_or_migrated_cache() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("album.jpg"), b"fixture").unwrap();
        std::fs::write(dir.path().join("song.webp"), b"fixture").unwrap();
        let resolver = CoverResolver {artwork:None,
            roots: vec![dir.path().into(), legacy.clone()],
        };
        assert_eq!(
            resolver.search_cover("cover://album.jpg?rev=3"),
            Some(crate::seed::path_to_file_uri(&legacy.join("album.jpg")))
        );
        assert_eq!(
            resolver.search_cover("cover://song.webp"),
            Some(crate::seed::path_to_file_uri(&dir.path().join("song.webp")))
        );
        assert!(
            resolver
                .search_cover("twilight-media://image/expired")
                .is_none()
        );
        assert!(resolver.search_cover("cover://legacy/album.jpg").is_none());
        let dto = serde_json::json!({"cover": "cover://album.jpg"});
        assert_eq!(resolver.current_cover(None, Some(&dto)), (resolver.search_cover("cover://album.jpg"), None));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn playback_publishes_a_granted_cover_from_an_online_library_row_without_a_queue_snapshot() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use twilight_core::{ArtworkSize, TwilightRuntimeConfig, twilight_plugins::proxy::{ProxyConfig, ProxyMode}};
        use twilight_core::twilight_db::library::{self, TrackInput};
        // Serve only the fixture image. No provider account or external HTTP connection.
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = proxy.local_addr().unwrap();
        let (release, send_image) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = proxy.accept().await.unwrap();
            let mut request = BufReader::new(&mut stream);
            let mut line = String::new();
            while request.read_line(&mut line).await.unwrap() > 0 && line != "\r\n" {
                line.clear();
            }
            send_image.await.unwrap();
            let png = include_bytes!("../../../resources/icon.png");
            let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", png.len());
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(png).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
        cfg.proxy = Some(ProxyConfig {mode: ProxyMode::Custom, custom_url: Some(format!("http://{address}")), no_proxy: Some("localhost".into()), ..Default::default()});
        cfg.auto_activate_bundled_providers = false;
        let rt = TwilightRuntime::new(cfg).unwrap();
        let cover = rt.artwork().grant("http://artwork.example/front.png").unwrap();
        let db = rt.app().db();
        library::upsert_tracks(db, &[TrackInput { id:"test:one".into(), source:"test".into(), cover_ref:Some(cover.clone()), ..Default::default() }]).unwrap();
        let mut row = library::get_track_by_id(db, "test:one").unwrap().unwrap();
        let resolver = CoverResolver::new(&rt);
        let resolved = |row: &TrackRecord| resolver.playback_cover(Some(row), None, ArtworkSize::Grid);
        assert_eq!(resolver.queue_cover(Some(&row), None).as_deref(), Some(cover.as_str()));
        let dto = serde_json::json!({"coverUrl": "http://artwork.example/front.png"});
        assert_eq!(resolver.queue_cover(None, Some(&dto)).as_deref(), Some(cover.as_str()));
        assert!(resolved(&row).is_none()); // Title can be published before artwork is ready.
        assert_eq!(resolver.playlist_cover(None, &dto).as_deref(), Some(cover.as_str()));
        let fallback = serde_json::json!({"cover": "data:image/png;base64,AAAA"});
        assert_eq!(resolver.playlist_cover(Some(&row), &fallback).as_deref(), fallback["cover"].as_str());
        release.send(()).unwrap();
        let uri = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if let Some(uri) = resolved(&row)
                    && rt.artwork().observe(&cover, ArtworkSize::Row).is_some()
                {
                    break uri;
                }
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            }
        }).await.unwrap();
        server.await.unwrap();
        assert!(uri.starts_with("data:image/"));
        row.cover_ref = None;
        row.cover_source = Some(cover);
        assert_eq!(resolved(&row).as_deref(), Some(uri.as_str()));
        rt.shutdown_async().await.unwrap();
    }

    #[test]
    fn populate_analytics_and_recent_projections_read_real_sqlite_stats() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = twilight_core::TwilightRuntimeConfig::isolated(dir.path(), None);
        let rt = TwilightRuntime::new(cfg).unwrap();

        let snap = serde_json::json!({
            "album": "Harbor",
            "duration": 210.0,
            "format": "FLAC",
            "sampleRate": 96000,
            "bitDepth": 24,
        })
        .to_string();
        rt.app()
            .stats()
            .record_playback_event(
                &twilight_core::ListeningEventInput {
                    stat_key: "streaming:ncm:ncm-1".into(),
                    title: "Live Harbor".into(),
                    artist: "Harbor Choir".into(),
                    day_key: None,
                    delta_seconds: 42.0,
                    delta_plays: 1,
                    delta_skips: 0,
                    delta_completions: 0,
                    played_at_ms: None,
                    cover: None,
                    cover_source: None,
                },
                "streaming",
                "ncm-1",
                Some(&snap),
            )
            .unwrap();

        let mut model = LocalPagesViewModel::default();
        model.recent_scope = twilight_core::RecentScope::All;
        populate_library_overview(&rt, &mut model).unwrap();
        assert_eq!(model.recent_tracks.len(), 1);
        assert_eq!(model.recent_tracks[0].title, "Live Harbor");
        assert_eq!(model.recent_tracks[0].sample_rate_hz, Some(96000));
        assert_eq!(model.recent_tracks[0].bit_depth, Some(24));

        model.recent_scope = twilight_core::RecentScope::Device;
        populate_recent(&rt, &mut model).unwrap();
        assert!(model.recent_tracks.is_empty());

        populate_analytics(&rt, &mut model).unwrap();
        assert_eq!(model.analytics_v2.total_plays, 1);
        assert!((model.analytics_v2.total_seconds - 42.0).abs() < 1e-6);
        assert_eq!(model.analytics_v2.ranked_tracks.len(), 1);
        assert_eq!(
            model
                .analytics_v2
                .favorite_track
                .as_ref()
                .map(|t| t.title.as_str()),
            Some("Live Harbor")
        );
        assert_eq!(model.analytics_v2.ranked_artists.len(), 1);
        assert_eq!(model.analytics.total_plays, 1);
        assert_eq!(model.analytics.top_artists[0].0, "Harbor Choir");

        // Verify populate_library delegates to populate_curation & populate_maintenance cleanly.
        twilight_core::twilight_db::library::upsert_tracks(
            rt.app().db(),
            &[twilight_core::twilight_db::library::TrackInput {
                id: "t-proj-1".into(),
                title: "Projection Check".into(),
                artist: "Harbor Choir".into(),
                album: "Harbor".into(),
                genre: "Ambient".into(),
                codec: "flac".into(),
                duration: 180.0,
                source: "local".into(),
                file_path: "D:/music/proj.flac".into(),
                ..Default::default()
            }],
        )
        .unwrap();
        let mut full_model = LocalPagesViewModel::default();
        populate_library(&rt, &mut full_model).unwrap();
        assert_eq!(full_model.genres.len(), 1);
        assert_eq!(full_model.curation.genres_count, 1);
        assert!(full_model.albums.is_empty() && full_model.artists.is_empty());
        use twilight_core::twilight_db::collection_view::{Kind, State};
        let grid = collection_grid(&rt, Kind::Albums, State::default(), "Harbor".into()).unwrap();
        assert_eq!(grid.albums[0].title, "Harbor");
        assert_eq!(grid.letter_offsets.unwrap()[(b'H' - b'A') as usize], Some(0));
    }
    #[test]
    fn themed_home_retains_thirty_newest_tracks_without_growing_the_table_preview() {
        use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};

        let dir = tempfile::tempdir().unwrap();
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(dir.path(), None);
        cfg.auto_activate_bundled_providers = false;
        let rt = TwilightRuntime::new(cfg).unwrap();
        let tracks = (1..=34)
            .map(|i| TrackInput {
                id: format!("s{i}"),
                title: format!("Song {i:02}"),
                file_path: format!("D:/test/s{i}.wav"),
                source: "local".into(),
                duration: 10.5,
                added_at: 1000 + i,
                last_played_at: if i <= 3 { 4 - i } else { 0 },
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let revision = upsert_tracks(rt.app().db(), &tracks).unwrap();
        let mut model = LocalPagesViewModel::default();
        populate_library(&rt, &mut model).unwrap();
        assert_eq!(model.content_revision, revision as u64);
        assert_eq!(model.total_library_tracks, 34);
        assert_eq!(model.total_library_duration_sec, 34.0 * 10.5);
        let ids = |rows: &[LibraryTrackItem]| rows.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&model.tracks), (1..=24).map(|i| format!("s{i}")).collect::<Vec<_>>());
        assert_eq!(ids(&model.added_tracks), (5..=34).rev().map(|i| format!("s{i}")).collect::<Vec<_>>());
        assert_eq!(ids(&model.recent_tracks), ["s3", "s2", "s1"]);
        model.recent_tracks.clear();
        populate_recent(&rt, &mut model).unwrap();
        assert_eq!(ids(&model.recent_tracks), ["s3", "s2", "s1"]);
    }

}
