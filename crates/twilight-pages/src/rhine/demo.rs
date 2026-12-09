//! The original three-cover demonstration is presentation state, never host music data.
use super::*;
use twilight_core::twilight_db::rhine_library::Genre;

#[derive(Default)]
pub(super) struct Demo {
    pub active: bool,
    pub genres: Vec<Genre>,
}
const CARDS: [(&str, &str, &str, &str, &str); 3] = [
    ("demo-sun", "日光留声", "ambient", "square.png", "方形封面"),
    (
        "demo-night",
        "夜间航线",
        "ambient",
        "portrait.png",
        "竖版封面",
    ),
    (
        "demo-mountain",
        "远山来信",
        "instrumental",
        "landscape.png",
        "横版封面",
    ),
];
fn albums() -> Vec<Album> {
    CARDS
        .into_iter()
        .map(|(id, title, genre, file, shape)| Album {
            id: id.into(),
            title: title.into(),
            artist: "RHINE · 演示封面".into(),
            year: Some(2026),
            genre_id: genre.into(),
            raw_genres: vec![
                if genre == "ambient" {
                    "Ambient"
                } else {
                    "Instrumental"
                }
                .into(),
            ],
            folder: format!("演示专辑 · {shape}"),
            cover_url: Some(format!("demo-covers/{file}")),
            ..Default::default()
        })
        .collect()
}
impl RhineView {
    pub fn demonstration_active(&self) -> bool {
        self.demo.active
    }
    pub(super) fn library_albums(&self) -> &[Album] {
        if self.demo.active { &[] } else { &self.albums }
    }
    pub(super) fn library_genres(&self) -> &[Genre] {
        if self.demo.active {
            &self.demo.genres
        } else {
            &self.genres
        }
    }
    pub(super) fn show_demonstration(&mut self, cx: &mut Context<Self>) {
        if !self.albums.is_empty() || !self.ready {
            return;
        }
        self.demo.genres = std::mem::take(&mut self.genres);
        self.demo.active = true;
        self.genres = [("ambient", "氛围音乐"), ("instrumental", "器乐")]
            .into_iter()
            .map(|(id, name)| Genre {
                id: id.into(),
                name: name.into(),
                ..Default::default()
            })
            .collect();
        self.albums = albums();
        self.catalog_track_count = 0;
        for (index, (id, _, _, file, _)) in CARDS.into_iter().enumerate() {
            if let Ok(cover) = CoverBitmap::load(
                &self.package_root.join("dist/demo-covers").join(file),
                u64::MAX - 8 - index as u64,
            ) {
                Arc::make_mut(&mut self.scene.covers).insert(id.into(), cover.clone());
                Arc::make_mut(&mut self.scene.selected_covers).insert(id.into(), cover);
            }
        }
        self.mode = ReadingMode::Shelf;
        self.scene.detail = false;
        self.scene.lyrics = false;
        self.scene.overview = false;
        self.return_snapshot = None;
        self.detail_switch = Default::default();
        self.tab_about = false;
        self.rebuild_columns();
        self.scene.select_album("demo-sun");
        self.status = "演示专辑 · 加入音乐后显示真实封面".into();
        cx.notify();
    }
    pub(super) fn clear_demonstration(&mut self) {
        if !self.demo.active {
            return;
        }
        self.demo.active = false;
        self.genres = std::mem::take(&mut self.demo.genres);
        self.albums.clear();
        for (id, _, _, _, _) in CARDS {
            Arc::make_mut(&mut self.scene.covers).remove(id);
            Arc::make_mut(&mut self.scene.selected_covers).remove(id);
        }
        self.status.clear();
        self.return_snapshot = None;
        self.detail_switch = Default::default();
        self.tab_about = false;
        self.scene.selected = ArchiveCell { lane: 0, row: 12 };
        if self.mode != ReadingMode::Lyrics {
            self.mode = ReadingMode::Shelf;
            self.scene.detail = false;
        }
        self.scene.overview = false;
    }
}

#[cfg(test)]
mod tests {
    use super::albums;
    #[test]
    fn original_demo_cards_have_no_host_tracks_or_collection_identity() {
        let rows = albums();
        assert_eq!(
            rows.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["demo-sun", "demo-night", "demo-mountain"]
        );
        assert!(rows.iter().all(|a| a.tracks.is_empty()
            && a.collection_id.is_empty()
            && a.producers.is_empty()
            && a.year == Some(2026)));
        assert_eq!(
            rows.iter()
                .map(|a| a.cover_url.as_deref().unwrap())
                .collect::<Vec<_>>(),
            [
                "demo-covers/square.png",
                "demo-covers/portrait.png",
                "demo-covers/landscape.png"
            ]
        );
    }
}
