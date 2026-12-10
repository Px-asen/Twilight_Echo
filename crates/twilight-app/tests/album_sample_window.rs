#![cfg(feature = "full")]

use std::sync::{Arc, Mutex};
use twilight_app::library_projection::{CoverResolver, artist_named, collection_row_source};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, library_view::LibraryView};
use twilight_core::twilight_db::{
    album_view::AlbumViewState,
    collection_search::{CollectionIndexCache, Kind},
    library::{TrackInput, album_member_window, collect_album_genres, upsert_tracks},
};

#[test]
fn album_header_tracks_the_real_loaded_window_and_empty_artist_credit() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = TwilightRuntime::new(TwilightRuntimeConfig::isolated(temp.path(), None)).unwrap();
    let db = runtime.app().db();
    upsert_tracks(db, &(0..402).map(|i|TrackInput {
        id:format!("sample-{i}"),title:format!("Track {i:03}"),artist:"Artist".into(),album:"Long album".into(),
        file_path:format!("D:/Long album/{i:03}.wav"),track_number:Some(i+1),source:"local".into(),
        codec:if i<200{"wav"}else{"flac"}.into(),genre:if i==0{"AC/DC|Ambient"}else if i<200{"Electronic"}else{"Jazz|Folk"}.into(),
        ..Default::default()
    }).collect::<Vec<_>>()).unwrap();
    let page=CollectionIndexCache::new(db.clone()).page(Kind::Albums,"Long album",0,20,None).unwrap();
    let window=album_member_window(db,&page.items[0].members,page.revision,"",&AlbumViewState::default()).unwrap();
    let summary=window.facts.album_genre.clone();
    let source=collection_row_source(Arc::new(Mutex::new(LibraryView::from_members(db.clone(),window))),CoverResolver::new(&runtime),true).unwrap();
    let facts=||source.sample.as_ref().unwrap().lock().unwrap().clone();
    (source.read)(0..10).unwrap();
    assert_eq!(facts().range,0..200);
    assert_eq!(collect_album_genres(summary.as_deref(),facts().genres.iter().map(String::as_str),"|"),["AC/DC","Ambient","Electronic"]);
    assert_eq!(facts().quality_label.as_deref(),Some("WAV"));
    (source.read)(205..215).unwrap();
    assert_eq!(facts().range,200..400);
    assert_eq!(collect_album_genres(summary.as_deref(),facts().genres.iter().map(String::as_str),"|"),["AC/DC","Ambient","Jazz","Folk"]);
    assert_eq!(facts().quality_label.as_deref(),Some("FLAC"));
    (source.read)(395..402).unwrap();
    assert_eq!(facts().range,200..402);
    (source.read)(0..10).unwrap();
    assert_eq!(facts().range,0..200);
    let existing=artist_named(&runtime,"Artist").unwrap();
    assert_eq!((existing.track_count,existing.album_count),(402,1));
    let absent=artist_named(&runtime,"群星").unwrap();
    assert_eq!((absent.name.as_str(),absent.track_count,absent.album_count),("群星",0,0));
}
