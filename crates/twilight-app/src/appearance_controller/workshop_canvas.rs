//! The original advanced canvas uses LocalDashboard/SongList with these 48 inert
//! preview tracks, rather than Studio's online preview or the listener's library.
use super::*;
#[path = "workshop_streaming_preview.rs"]
mod streaming;
pub(super) use streaming::render as streaming_page;
use twilight_pages::local_pages::{
    AlbumSummaryItem, ArtistProfileModel, LibraryTrackItem, LocalPageRoute, LocalPagesView,
    LocalPagesViewModel,
};

pub(super) fn local_page(
    surface: WorkshopSurface,
    state: WorkshopPreviewState,
    theme: &ActiveThemeState,
    width: f32,
) -> LocalPagesView {
    let titles = ["夜空中的旋律", "初夏的风", "Twilight Echo", "遥远的星光"];
    let artists = ["示例歌手", "Hatsune Miku"];
    let albums = ["青色回忆", "星海"];
    let tracks: Vec<_> = (0..if state == WorkshopPreviewState::Empty { 0 } else { 48 })
        .map(|i| LibraryTrackItem {
            local_artist_links: Vec::new(),
            id: format!("workshop-preview:{i}"),
            title: titles[i % 4].into(),
            artist: artists[i % 2].into(),
            album: albums[i % 2].into(),
            duration_sec: (180 + i * 3) as f64,
            cover_url: None,
            explicit: false,
            rating: 0,
            rating_steps: None,
            format_badge: "FLAC".into(),
            version_label: None,
            metadata_match_label: None,
            sample_rate_hz: Some(44100),
            bit_depth: Some(16),
        })
        .collect();
    let mut model = LocalPagesViewModel {
        route: if surface == WorkshopSurface::LocalLibrary {
            LocalPageRoute::SongList
        } else {
            LocalPageRoute::Home
        },
        theme_mode: if theme.tone == ThemeTone::Dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        viewport_width_px: width,
        home_page_mode: twilight_core::HomePageMode::Local,
        total_library_tracks: tracks.len(),
        total_library_duration_sec: tracks.iter().map(|t| t.duration_sec).sum(),
        recent_tracks: tracks.iter().take(6).cloned().collect(),
        added_tracks: tracks.iter().rev().take(6).cloned().collect(),
        tracks,
        ..Default::default()
    };
    if surface == WorkshopSurface::LocalLibrary {
        model.tracks.sort_by_cached_key(|track| twilight_core::twilight_db::pinyin::build_zh_sort_key(&track.title));
    }
    for i in 0..if state == WorkshopPreviewState::Empty { 0 } else { 2 } {
        model.albums.push(AlbumSummaryItem { compilation: false,
            id: format!("sample-album-{i}"),
            title: albums[i].into(),
            artist: artists[i].into(),
            track_count: 24,
            release_date: None,
            cover_url: None,
            genre: None,
            rating: 0,
        });
        model.artists.push(ArtistProfileModel {
            id: format!("sample-artist-{i}"),
            name: artists[i].into(),
            aliases: vec![],
            bio: String::new(),
            cover_url: None,
            album_count: 1,
            track_count: 24,
        });
    }
    if matches!(surface,WorkshopSurface::LocalHome|WorkshopSurface::App) {
        // LocalDashboard previewTracks supplies the first six fallback ranks.
        // Its albumShelf is deliberately empty outside the database dashboard.
        model.home_shelves.rank=model.tracks.iter().take(6).map(|track|twilight_pages::local_pages::HomeRank {
            key:track.id.clone(),track_id:Some(track.id.clone()),title:track.title.clone(),
            artist:track.artist.clone(),cover:track.cover_url.clone(),..Default::default()
        }).collect();
    }
    let mut page = LocalPagesView::new(model, Default::default());
    page.home_host_width = Some(width);
    page.appearance_preview = true;
    page
}

/// The authoring selection uses the same state predicate as the painted decoration.
pub(super) fn includes_condition(state: WorkshopPreviewState, condition: twilight_theme::WorkshopLayerStateCondition) -> bool {
    use twilight_theme::WorkshopLayerStateCondition as Condition;
    match condition {
        Condition::Always => true,
        Condition::Empty => state == WorkshopPreviewState::Empty,
        Condition::Loading => state == WorkshopPreviewState::Loading,
        Condition::Done => state == WorkshopPreviewState::Done,
        Condition::Listening => state == WorkshopPreviewState::Listening,
    }
}
pub(super) fn surface_includes_condition(surface: WorkshopSurface, state: WorkshopPreviewState, condition: twilight_theme::WorkshopLayerStateCondition) -> bool {
    use twilight_theme::WorkshopLayerStateCondition as Condition;
    if surface==WorkshopSurface::Player && !matches!(condition,Condition::Always|Condition::Listening) {return false;}
    includes_condition(state,condition)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn empty_workshop_library_has_no_sample_tracks_or_collection_counts() {
        let theme = ActiveThemeState::default();
        let page = local_page(WorkshopSurface::LocalLibrary, WorkshopPreviewState::Empty, &theme, 1180.);
        assert!(page.model.tracks.is_empty());
        assert!(page.model.albums.is_empty());
        assert_eq!(page.model.total_library_tracks, 0);
        let populated = local_page(WorkshopSurface::LocalLibrary, WorkshopPreviewState::Normal, &theme, 1180.);
        assert_eq!(populated.model.tracks.len(), 48);
        assert_eq!(populated.model.tracks[0].id, "workshop-preview:1");
        let empty_home=local_page(WorkshopSurface::LocalHome, WorkshopPreviewState::Empty, &theme, 1180.);
        assert_eq!(empty_home.model.home_page_mode,twilight_core::HomePageMode::Local);
        let home=local_page(WorkshopSurface::LocalHome,WorkshopPreviewState::Normal,&theme,1180.);
        assert_eq!(home.model.home_shelves.rank.iter().map(|r|r.track_id.as_deref().unwrap()).collect::<Vec<_>>(),(0..6).map(|i|format!("workshop-preview:{i}")).collect::<Vec<_>>());
        assert!(home.model.home_shelves.albums.is_empty(),"original previewTracks has no database albumShelf");
        assert!(empty_home.model.home_shelves.rank.is_empty());
    }
    #[core::prelude::v1::test]
    fn conditional_layer_hit_testing_follows_preview_state() {
        use twilight_theme::WorkshopLayerStateCondition as Condition;
        for state in WorkshopPreviewState::ALL {
            assert!(includes_condition(*state, Condition::Always));
            for (condition, matching) in [(Condition::Empty, WorkshopPreviewState::Empty), (Condition::Loading, WorkshopPreviewState::Loading), (Condition::Done, WorkshopPreviewState::Done), (Condition::Listening, WorkshopPreviewState::Listening)] {
                assert_eq!(includes_condition(*state, condition), *state == matching);
            }
        }
        for state in WorkshopPreviewState::ALL {
            assert!(!surface_includes_condition(WorkshopSurface::Player,*state,Condition::Empty));
            assert!(!surface_includes_condition(WorkshopSurface::Player,*state,Condition::Loading));
            assert!(!surface_includes_condition(WorkshopSurface::Player,*state,Condition::Done));
            assert_eq!(surface_includes_condition(WorkshopSurface::Player,*state,Condition::Listening),*state==WorkshopPreviewState::Listening);
        }
    }
}
