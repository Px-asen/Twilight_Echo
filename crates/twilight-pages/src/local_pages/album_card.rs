//! AlbumCard/AlbumArtwork content is identical in collections and artist shelves.
use super::collection_grid::css;
use gpui::{prelude::*, *};
use twilight_theme::native_style::Element as Node;
use twilight_ui::{UiLocale, l, native_style_scope::current};

pub struct Contents {
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    /// ArtistDetailPage passes showTrackCount=false; dates remain visible.
    pub count: Option<usize>,
    pub cover: Option<String>,
    pub side: Option<f32>,
    pub dark: bool,
}
pub fn contents<E: ParentElement>(card: E, album: Contents, locale: UiLocale) -> E {
    let artwork = css::node(div().w_full().flex_shrink_0().overflow_hidden()
        .when_some(album.side, |d, side| d.h(px(side)))
        .when(album.side.is_none(), |d| d.aspect_square())
        .child(Artwork { cover: album.cover, dark: album.dark, side: album.side }),
        Node::new("div", &["album-artwork"]).attribute(css::ARTWORK, "").attribute(css::ALBUM, ""));
    let date = super::collection_grid::release_date_label_for(album.date.as_deref(), locale);
    let meta = album.count.map_or_else(|| date.clone(), |count| format!("{date} · {count} {}", l(locale, "首", "tracks")));
    let info = css::node(div().w_full().min_w_0().flex().flex_col()
        .child(css::node(div().min_w_0().line_clamp(2).text_ellipsis().child(album.title),
            css::album("span", &["local-album-name"])))
        .child(css::node(div().min_w_0().text_ellipsis().child(if album.artist.is_empty() {
            l(locale, "未知歌手", "Unknown Artist").to_owned()
        } else { album.artist }), css::album("span", &["local-album-artist"])))
        .child(css::node(div().min_w_0().text_ellipsis().child(meta),
            css::album("span", &["local-album-meta"]))), css::album("span", &["local-album-info"]));
    card.child(artwork).child(info)
}
#[derive(IntoElement)]
struct Artwork { cover: Option<String>, dark: bool, side: Option<f32> }
impl RenderOnce for Artwork {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let clip = current(w, cx).map(|c| c.current_style());
        let fallback = crate::playing_music::stage::default_art(!self.dark);
        let src = self.cover.map(|v| twilight_ui::icons::resolve_image_source(&v))
            .unwrap_or_else(|| fallback.clone());
        css::node(img(src).size_full().object_fit(ObjectFit::Cover)
            .when_some(self.side, |image, side| image.cached_thumbnail(px(side))),
            Node::new("img", &["album-artwork-image"]).attribute(css::ARTWORK, ""))
            .resolve_style(move |mut image, style, w, _| {
                if let Some(clip) = &clip {
                    for (index, key) in ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"].iter().enumerate() {
                        let radius = css::number(clip, key, 0., w).max(style.map(|s| css::number(s, key, 0., w)).unwrap_or(0.));
                        match index {
                            0 => image.style().corner_radii.top_left = Some(px(radius).into()),
                            1 => image.style().corner_radii.top_right = Some(px(radius).into()),
                            2 => image.style().corner_radii.bottom_right = Some(px(radius).into()),
                            _ => image.style().corner_radii.bottom_left = Some(px(radius).into()),
                        }
                    }
                }
                let radii = image.style().corner_radii.clone();
                image.with_fallback(move || {
                    let mut image = img(fallback.clone()).size_full().object_fit(ObjectFit::Cover);
                    image.style().corner_radii = radii.clone();
                    image.into_any_element()
                })
            })
    }
}
