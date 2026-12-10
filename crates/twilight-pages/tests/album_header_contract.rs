use twilight_pages::{album_rating::concise_album_with_genres_for, local_pages::AlbumSummaryItem};
use twilight_ui::UiLocale;

#[test]
fn explicit_compilation_precedes_ep_without_inferring_it_from_various_artists() {
    let mut album: AlbumSummaryItem = serde_json::from_value(serde_json::json!({
        "id":"album", "title":"Compilation", "artist":"群星", "release_date":null,
        "track_count":2, "cover_url":null, "genre":"AC/DC|Rock", "rating":0
    })).unwrap();
    assert_eq!(album.type_text(UiLocale::ZhCn), "单曲 / EP");
    album.compilation = true;
    assert_eq!(album.type_text(UiLocale::ZhCn), "合辑");
    assert_eq!(album.type_text(UiLocale::EnUs), "Compilation");
    let summary = concise_album_with_genres_for(&album, album.type_text(UiLocale::ZhCn), None, None,
        &["AC/DC".into(), "Rock".into()], UiLocale::ZhCn);
    assert!(summary.contains("本合辑共收录 2 首曲目"));
    assert!(summary.contains("流派涵盖 AC/DC / Rock"));
}
