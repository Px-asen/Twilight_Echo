//! Stable, revision-bound projections for the native Rhine CD library.
//! Collection identities and member order are shared with the ordinary library.
use crate::{
    DbError, DbResult, TwilightDb,
    collection_search::{CollectionIndexCache, Kind},
    library::{get_browse_revision_conn, get_track_by_id_conn},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

/// Original artist grouping folds compatibility characters, whitespace and case.
pub fn artist_key(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
/// Display names preserve authored spelling; only repeated whitespace is folded.
pub fn artist_label(value: &str) -> String {
    let label = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        "未知歌手".into()
    } else {
        label
    }
}

/// The original experience uses this digest as its persistent album ID. It is
/// an identity mapping, independent of file contents, paths or export checksums.
pub fn album_id(collection_id: &str) -> String {
    format!("album-{:x}", Sha256::digest(collection_id.as_bytes()))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub album_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub duration: f64,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub format: String,
    pub codec: Option<String>,
    pub bits_per_sample: Option<i64>,
    pub sample_rate: Option<i64>,
    pub bitrate: Option<i64>,
    pub number_of_channels: Option<i64>,
    pub lossless: bool,
    pub favorite: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Producer {
    pub name: String,
    pub role: String,
    pub source: String,
    pub track_id: Option<String>,
    pub track_title: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Album {
    pub id: String,
    /// Host-only canonical collection reference; UI commands use `id`.
    #[serde(skip)]
    pub collection_id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i64>,
    pub disc_count: i64,
    pub genre_id: String,
    pub raw_genres: Vec<String>,
    pub folder: String,
    pub cover_url: Option<String>,
    pub track_count: usize,
    pub total_duration: f64,
    pub tracks: Vec<Track>,
    pub producers: Vec<Producer>,
    pub offline: bool,
    pub description: Option<String>,
    pub description_source: Option<Value>,
    pub local_note: Option<String>,
    pub introduction: Option<Value>,
    pub credits_lookup: Option<Value>,
    pub online: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Genre {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub album_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Root {
    pub path: String,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scan {
    pub running: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Page {
    pub version: u32,
    pub revision: i64,
    pub offset: usize,
    pub total: usize,
    pub albums: Vec<Album>,
    pub genres: Vec<Genre>,
    pub roots: Vec<Root>,
    pub scan: Scan,
    pub online_enabled: bool,
}

pub struct Reader {
    db: TwilightDb,
    index: Arc<CollectionIndexCache>,
}

impl Reader {
    pub fn new(db: TwilightDb) -> Self {
        Self {
            index: Arc::new(CollectionIndexCache::new(db.clone())),
            db,
        }
    }

    pub fn with_index(db: TwilightDb, index: Arc<CollectionIndexCache>) -> Self {
        Self { db, index }
    }

    /// Every page is read in one SQLite snapshot. A mutation between pages is
    /// rejected so the caller can retry without publishing a mixed library.
    pub fn page(&self, offset: usize, limit: usize, expected: Option<i64>) -> DbResult<Page> {
        if !(1..=100).contains(&limit) || offset > 10_000_000 {
            return Err(DbError::invalid_arg("曲库专辑分页无效"));
        }
        let headers = self.index.catalog_page(Kind::Albums, offset, limit)?;
        if let Some(expected) = expected
            && expected != headers.revision
        {
            return Err(DbError::StaleRevision {
                expected,
                actual: headers.revision,
            });
        }
        self.hydrate(headers, true, true)
    }

    /// Summary and detail endpoints share the exact collection identities with the shelf.
    pub fn list(&self, offset: usize, limit: usize) -> DbResult<Page> {
        if !(1..=500).contains(&limit) || offset > 10_000_000 {
            return Err(DbError::invalid_arg("曲库专辑分页无效"));
        }
        let mut headers = self
            .index
            .catalog_page(Kind::Albums, offset, limit.min(100))?;
        while headers.items.len() < limit && offset + headers.items.len() < headers.total {
            let next = self.index.catalog_page(
                Kind::Albums,
                offset + headers.items.len(),
                (limit - headers.items.len()).min(100),
            )?;
            if next.revision != headers.revision {
                return Err(DbError::StaleRevision {
                    expected: headers.revision,
                    actual: next.revision,
                });
            }
            if next.items.is_empty() {
                return Err(DbError::invalid_arg("曲库专辑分页中断"));
            }
            headers.items.extend(next.items);
        }
        self.hydrate(headers, false, false)
    }

    fn select_headers(
        &self,
        mut select: impl FnMut(&crate::collection_search::Item) -> bool,
    ) -> DbResult<crate::collection_search::Page> {
        let mut headers = self.index.catalog_page(Kind::Albums, 0, 100)?;
        let mut offset = headers.items.len();
        headers.items.retain(|item| select(item));
        while offset < headers.total {
            let next = self.index.catalog_page(Kind::Albums, offset, 100)?;
            if next.revision != headers.revision {
                return Err(DbError::StaleRevision {
                    expected: headers.revision,
                    actual: next.revision,
                });
            }
            if next.items.is_empty() {
                return Err(DbError::invalid_arg("曲库专辑分页中断"));
            }
            offset += next.items.len();
            headers
                .items
                .extend(next.items.into_iter().filter(|item| select(item)));
        }
        headers.total = headers.items.len();
        Ok(headers)
    }

    pub fn album(&self, id: &str) -> DbResult<Option<Album>> {
        let headers = self.select_headers(|item| {
            album_id(item.summary["id"].as_str().unwrap_or_default()) == id
        })?;
        Ok(self
            .hydrate(headers, true, false)?
            .albums
            .into_iter()
            .next())
    }

    pub fn search_albums(&self, query: &str) -> DbResult<Page> {
        let query = crate::search_relevance::normalize(query);
        let mut headers = self.select_headers(|item| {
            ["name", "path", "artist"].into_iter().any(|key| {
                let value = item.summary[key].as_str().unwrap_or_default();
                crate::search_relevance::normalize(value).contains(&query)
                    || crate::pinyin::get_pinyin_initials(value).contains(&query)
            })
        })?;
        headers.items.truncate(80);
        self.hydrate(headers, false, false)
    }

    pub fn track_albums(&self, ids: &[String], expected: i64) -> DbResult<HashMap<String, String>> {
        if ids.is_empty() {
            crate::collection_search::confirm(&self.db, Kind::Albums, expected)?;
            return Ok(HashMap::new());
        }
        let wanted = ids.iter().collect::<HashSet<_>>();
        let headers =
            self.select_headers(|item| item.members.iter().any(|id| wanted.contains(id)))?;
        if headers.revision != expected {
            return Err(DbError::StaleRevision {
                expected,
                actual: headers.revision,
            });
        }
        let mut output = HashMap::new();
        for item in headers.items {
            let album = album_id(item.summary["id"].as_str().unwrap_or_default());
            for id in &item.members {
                if wanted.contains(id) {
                    output.entry(id.clone()).or_insert_with(|| album.clone());
                }
            }
        }
        crate::collection_search::confirm(&self.db, Kind::Albums, expected)?;
        Ok(output)
    }

    /// The host search shows the first insertion-ordered page for an empty query.
    /// Keep unified search's deliberate empty-query behavior separate.
    pub fn search_tracks(&self, query: &str) -> DbResult<(i64, Vec<Value>)> {
        let (revision, items) = if crate::search_relevance::normalize(query).is_empty() {
            let snapshot = crate::library::query_window_snapshot(
                &self.db,
                &crate::library::LibraryQuery {
                    sort: crate::library::LibrarySort::RowOrder,
                    ..Default::default()
                },
            )?;
            let page = crate::library::LibraryPagedReader::default()
                .hydrate_window(&self.db, &snapshot, 0, 100)?;
            let items = self.db.read(|conn| {
                page.items
                    .iter()
                    .map(|t| Ok((t.clone(), crate::music_search::track_data(conn, t)?)))
                    .collect::<DbResult<Vec<_>>>()
            })?;
            (snapshot.library_revision, items)
        } else {
            let page = crate::music_search::local_page(&self.db, query, 0, 100, None)?;
            (page.library_revision, page.items)
        };
        let ids = items
            .iter()
            .filter(|(t, _)| t.source == "local")
            .map(|(t, _)| t.id.clone())
            .collect::<Vec<_>>();
        let bindings = self.track_albums(&ids, revision)?;
        let values = items
            .into_iter()
            .map(|(track, mut value)| {
                if track.source == "local" {
                    value["albumId"] = bindings.get(&track.id).cloned().unwrap_or_default().into();
                }
                value
            })
            .collect();
        Ok((revision, values))
    }

    fn hydrate(
        &self,
        headers: crate::collection_search::Page,
        full: bool,
        include_genres: bool,
    ) -> DbResult<Page> {
        let offset = headers.offset;
        self.db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let revision = get_browse_revision_conn(&tx, "library")?;
            if revision != headers.revision {
                return Err(DbError::StaleRevision {
                    expected: headers.revision,
                    actual: revision,
                });
            }
            let mut albums = Vec::with_capacity(headers.items.len());
            for item in headers.items {
                let collection_id = item.summary["id"].as_str().unwrap_or_default().to_owned();
                let id = album_id(&collection_id);
                let mut tracks = Vec::with_capacity(if full { item.members.len() } else { 0 });
                let mut dates = Vec::new();
                let mut genre = String::new();
                let mut total_duration = 0.;
                let mut disc_count = 1;
                for (index, track_id) in item.members.iter().enumerate() {
                    let track = get_track_by_id_conn(&tx, track_id)?
                        .ok_or_else(|| DbError::NotFound("专辑曲目已移除".into()))?;
                    if index == 0 {
                        genre = track.genre.clone();
                    }
                    if let Some(date) = track.release_date.as_deref() {
                        dates.push(date.to_owned());
                    }
                    total_duration += track.duration.max(0.);
                    disc_count = disc_count.max(track.disc_number.unwrap_or(1));
                    if full {
                        tracks.push(Track {
                            id: track.id,
                            album_id: id.clone(),
                            title: track.title,
                            artist: track.artist,
                            album: track.album,
                            source: track.source,
                            duration: track.duration,
                            track_number: track.track_number,
                            disc_number: track.disc_number,
                            format: track.codec.clone(),
                            codec: (!track.codec.is_empty()).then_some(track.codec),
                            bits_per_sample: track.bits_per_sample,
                            sample_rate: track.sample_rate,
                            bitrate: track.bitrate,
                            number_of_channels: track.channels,
                            lossless: track.is_lossless,
                            favorite: track.is_favorite,
                        });
                    }
                }
                albums.push(Album {
                    id,
                    collection_id,
                    title: item.summary["name"].as_str().unwrap_or_default().into(),
                    artist: item.summary["artist"].as_str().unwrap_or_default().into(),
                    year: majority_year(&dates),
                    disc_count,
                    genre_id: if genre.is_empty() {
                        "未分类".into()
                    } else {
                        genre
                    },
                    cover_url: item.summary["cover"].as_str().map(str::to_owned),
                    track_count: item.members.len(),
                    total_duration,
                    tracks,
                    ..Default::default()
                });
            }
            let mut names = Vec::new();
            if include_genres {
                let mut seen = HashSet::new();
                let mut st = tx.prepare("SELECT genre FROM tracks ORDER BY rowid_seq")?;
                for row in st.query_map([], |r| r.get::<_, String>(0))? {
                    let split = crate::identity::split_genre_values(&row?);
                    for name in if split.is_empty() {
                        vec!["未知流派".into()]
                    } else {
                        split
                    } {
                        if seen.insert(name.clone()) {
                            names.push(name);
                        }
                    }
                }
                drop(st);
            }
            names.sort_by(|a, b| crate::logical_tracks::title_order(a, b));
            let genres = names
                .into_iter()
                .map(|name| Genre {
                    id: name.clone(),
                    name,
                    ..Default::default()
                })
                .collect();
            tx.commit()?;
            Ok(Page {
                version: 1,
                revision,
                offset,
                total: headers.total,
                albums,
                genres,
                ..Default::default()
            })
        })
    }
}

fn majority_year(dates: &[String]) -> Option<i64> {
    let mut counts: Vec<(i64, usize)> = Vec::new();
    for date in dates {
        let Some(year) = date
            .get(..4)
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|y| *y > 0)
        else {
            continue;
        };
        if let Some((_, n)) = counts.iter_mut().find(|(y, _)| *y == year) {
            *n += 1;
        } else {
            counts.push((year, 1));
        }
    }
    let mut selected = None;
    let mut count = 0;
    for (year, n) in counts {
        if n > count {
            selected = Some(year);
            count = n;
        }
    }
    selected
}

pub(crate) fn collection_bindings(conn: &rusqlite::Connection) -> DbResult<Value> {
    let groups = crate::collection_search::groups(conn, Kind::Albums, None)?;
    let mut result = Vec::with_capacity(groups.len());
    for group in groups {
        let collection = group.summary["id"].as_str().unwrap_or_default();
        let mut statement = conn.prepare("SELECT DISTINCT t.album_key FROM json_each(?1) m JOIN tracks t ON t.id=m.value ORDER BY t.album_key")?;
        let aliases = statement
            .query_map([serde_json::to_string(&group.members)?], |r| {
                r.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        result.push(serde_json::json!({"id":album_id(collection),"collectionId":collection,"aliases":aliases}));
    }
    Ok(Value::Array(result))
}

#[cfg(test)]
mod artist_grouping_tests {
    use super::{artist_key, artist_label};
    #[test]
    fn formatting_is_grouped_without_rewriting_display_names() {
        assert_eq!(artist_key("  ＡＢＣ\u{3000}  Band  "), "abc band");
        assert_eq!(artist_key("Cafe\u{301}"), artist_key("Café"));
        assert_eq!(artist_key(" \t\n"), "");
        assert_eq!(artist_label("  ＡＢＣ \t Band  "), "ＡＢＣ Band");
        assert_eq!(artist_label(" \t"), "未知歌手");
        assert_ne!(artist_key("AB"), artist_key("A B"));
    }
}
