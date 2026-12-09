use super::{Album, ArchiveColumn, SortMode};
use twilight_core::twilight_db::{
    pinyin::compare_zh_numeric,
    rhine_library::{Genre, artist_key, artist_label},
};

pub(super) fn build(albums: &[Album], genres: &[Genre], mode: SortMode) -> Vec<ArchiveColumn> {
    let mut ordered = albums.iter().collect::<Vec<_>>();
    if mode != SortMode::Genre {
        ordered.sort_by(|a, b| {
            let artist = if mode == SortMode::Artist {
                let (a, b) = (artist_key(&a.artist), artist_key(&b.artist));
                compare_zh_numeric(&a, &b).then(a.cmp(&b))
            } else {
                std::cmp::Ordering::Equal
            };
            artist
                .then_with(|| compare_zh_numeric(&artist_key(&a.title), &artist_key(&b.title)))
                .then(a.id.cmp(&b.id))
        });
    }
    if mode == SortMode::Album {
        return ordered
            .chunks(12)
            .enumerate()
            .map(|(chunk, albums)| {
                let start = chunk * 12 + 1;
                ArchiveColumn {
                    id: format!("albums-{chunk}"),
                    name: format!("{start:02}–{:02}", start + albums.len() - 1),
                    albums: albums.iter().map(|a| a.id.clone()).collect(),
                }
            })
            .collect();
    }
    let mut columns = Vec::<ArchiveColumn>::new();
    if mode == SortMode::Genre {
        for genre in genres {
            if albums.iter().any(|a| a.genre_id == genre.id)
                && !columns.iter().any(|c| c.id == genre.id)
            {
                columns.push(ArchiveColumn {
                    id: genre.id.clone(),
                    name: genre.name.clone(),
                    albums: Vec::new(),
                });
            }
        }
    }
    for album in ordered {
        let key = if mode == SortMode::Artist {
            artist_key(&album.artist)
        } else {
            album.genre_id.clone()
        };
        let index = columns.iter().position(|c| c.id == key).unwrap_or_else(|| {
            columns.push(ArchiveColumn {
                id: key.clone(),
                name: if mode == SortMode::Artist {
                    artist_label(&album.artist)
                } else if key.is_empty() {
                    "未分类".into()
                } else {
                    key.clone()
                },
                albums: Vec::new(),
            });
            columns.len() - 1
        });
        columns[index].albums.push(album.id.clone());
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    fn album(id: &str, title: &str, artist: &str, genre: &str) -> Album {
        Album {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            genre_id: genre.into(),
            ..Default::default()
        }
    }
    #[test]
    fn genre_keeps_host_order_and_duplicate_labels_separate() {
        let albums = vec![
            album("a", "Z", "X", "z"),
            album("b", "A", "X", "a"),
            album("c", "B", "X", "z"),
            album("d", "C", "X", "other"),
        ];
        let genres = vec![
            Genre {
                id: "z".into(),
                name: "Same".into(),
                ..Default::default()
            },
            Genre {
                id: "a".into(),
                name: "Same".into(),
                ..Default::default()
            },
        ];
        let columns = build(&albums, &genres, SortMode::Genre);
        assert_eq!(
            columns.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["z", "a", "other"]
        );
        assert_eq!(columns[0].albums, ["a", "c"]);
    }
    #[test]
    fn album_sort_uses_numeric_title_order_and_twelve_item_columns() {
        let albums = (1..=25)
            .rev()
            .map(|i| album(&format!("id-{i}"), &format!("Title {i}"), "X", "g"))
            .collect::<Vec<_>>();
        let columns = build(&albums, &[], SortMode::Album);
        assert_eq!(
            columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["01–12", "13–24", "25–25"]
        );
        assert_eq!(columns[0].albums.first().unwrap(), "id-1");
        assert_eq!(columns[1].albums.first().unwrap(), "id-13");
    }
    #[test]
    fn artist_grouping_folds_fullwidth_and_spaces_without_changing_labels() {
        let albums = vec![
            album("b", "Title 10", "  Ａ　Band ", "g"),
            album("a", "Title 2", "a  band", "g"),
            album("c", "Title 1", "B", "g"),
        ];
        let columns = build(&albums, &[], SortMode::Artist);
        assert_eq!(columns.len(), 2);
        assert_eq!(columns[0].albums, ["a", "b"]);
        assert_eq!(columns[0].name, "a band");
    }
}
