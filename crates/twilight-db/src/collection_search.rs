//! Collection search has global source-prefix pages, independent of song relevance order.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{TrackRecord, get_browse_revision_conn, get_track_by_id_conn},
    logical_tracks::title_order,
    search_relevance::normalize,
    search_spelling::{Index, tolerance},
};
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use icu_locale_core::locale;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Albums,
    Artists,
    Playlists,
}
impl Kind {
    pub fn method(self) -> &'static str {
        match self {
            Self::Albums => "searchAlbums",
            Self::Artists => "searchArtists",
            Self::Playlists => "searchPlaylists",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
        }
    }
    fn revision_scope(self) -> &'static str {
        if self == Self::Playlists {
            "playlists"
        } else {
            "library"
        }
    }
}
#[derive(Debug, Clone)]
pub struct Item {
    pub summary: Value,
    pub members: Vec<String>,
}
#[derive(Debug, Clone)]
pub struct Page {
    pub items: Vec<Arc<Item>>,
    pub total: usize,
    pub revision: i64,
    pub offset: usize,
    pub kind: Kind,
}
pub(crate) static FILE_ORDER: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    let mut prefs: CollatorPreferences = locale!("zh").into();
    // Numeric ordering is part of the source's filename/disc-track display order.
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    Collator::try_new(prefs, options).expect("compiled Chinese collation")
});
fn cancelled(cancel: Option<&AtomicBool>) -> DbResult<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        Err(DbError::invalid_arg("搜索已取消"))
    } else {
        Ok(())
    }
}
fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").into()
}
fn album_text(s: &str) -> String {
    s.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn path_key(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if matches!(ch, '/' | '\\') {
            if !out.ends_with('\\') {
                out.push('\\');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim_end_matches('\\').to_lowercase()
}
fn directory(path: &str) -> String {
    let path = path.replace('/', "\\");
    path.trim_end_matches('\\')
        .rsplit_once('\\')
        .map_or("", |(p, _)| p)
        .into()
}
pub(crate) fn album_key(track: &Value) -> String {
    let id = text(track, "albumId");
    if !id.trim().is_empty() {
        return format!("id:{}", id.trim());
    }
    let album = text(track, "album");
    let album = album_text(if album.is_empty() {
        "未知专辑"
    } else {
        &album
    });
    let artist = text(track, "artist");
    let owner = text(track, "albumArtist");
    if !owner.trim().is_empty() && owner.trim().to_lowercase() != artist.trim().to_lowercase() {
        return format!("name:{}\u{1f}{album}", owner.trim().to_lowercase());
    }
    let mut dir = text(track, "dir").trim().to_owned();
    if dir.is_empty() {
        dir = directory(&text(track, "filePath"));
    }
    if !dir.is_empty() {
        return format!("dir:{}\u{1f}{album}", path_key(&dir));
    }
    format!(
        "name:{}\u{1f}{album}",
        if !owner.trim().is_empty() {
            owner.trim()
        } else if !artist.trim().is_empty() {
            artist.trim()
        } else {
            "未知艺术家"
        }
        .to_lowercase()
    )
}
fn cover_identity(track: &Value) -> String {
    let cover = text(track, "cover").trim().to_owned();
    if cover.is_empty() {
        return cover;
    }
    let source = text(track, "coverSource");
    if cover.to_lowercase().starts_with("twilight-media://image/") && !source.trim().is_empty() {
        source.trim().to_lowercase()
    } else {
        cover.to_lowercase()
    }
}
fn artist_names(track: &Value) -> Vec<String> {
    let structured = track["artists"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|v| v["name"].as_str().is_some_and(|s| !s.trim().is_empty()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let tags = &track["identityTags"];
    let mut file = Vec::new();
    let ncm = tags["ncm"]["artists"].as_array();
    if tags["version"] == 1 && tags["scope"] == "audio_file" {
        if let Some(artists) = ncm {
            file = artists
                .iter()
                .filter_map(|a| a["name"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        } else if tags["artists"]["origin"] == "audio_tag" {
            file = tags["artists"]["value"]
                .as_array()
                .into_iter()
                .flatten()
                .take(64)
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
    }
    let mut unique = HashSet::new();
    file.retain(|name| unique.insert(name.clone()));
    let explicit =
        structured.len() > 1 || structured.first().is_some_and(|v| v.get("id").is_some());
    let copied = structured.len() == 1
        && file.len() == 1
        && structured[0]["name"].as_str().unwrap().trim() == file[0];
    let names = if !structured.is_empty() && (explicit || !copied) {
        structured
            .iter()
            .map(|v| v["name"].as_str().unwrap().trim().to_owned())
            .collect()
    } else if file.len() > 1 || ncm.is_some_and(|v| !v.is_empty()) {
        file
    } else {
        crate::identity::library_artist_credits(
            file.first()
                .map_or(track["artist"].as_str().unwrap_or(""), String::as_str),
        )
    };
    let mut seen = HashSet::new();
    let mut names: Vec<String> = names
        .into_iter()
        .filter(|n| !n.is_empty() && seen.insert(n.clone()))
        .collect();
    if names.is_empty() {
        names.push("未知艺术家".into());
    }
    names
}
fn owner(owners: &HashSet<String>, artists: &HashSet<String>) -> String {
    let meaningful = |s: &&String| {
        !s.trim().is_empty()
            && !matches!(
                s.trim().to_lowercase().as_str(),
                "unknown" | "unknown artist" | "未知艺术家" | "未知歌手"
            )
    };
    let owners = owners.iter().filter(meaningful).collect::<Vec<_>>();
    let artists = artists.iter().filter(meaningful).collect::<Vec<_>>();
    if owners.len() == 1 {
        owners[0].clone()
    } else if artists.len() == 1 {
        artists[0].clone()
    } else if artists.len() > 1 {
        "群星".into()
    } else {
        "未知歌手".into()
    }
}
struct Group {
    item: Item,
    owners: HashSet<String>,
    artists: HashSet<String>,
    first: Value,
    first_seq: i64,
    cover_seq: Option<i64>,
    cover_track: Option<Value>,
    names: HashSet<String>,
}
fn order_index(v: &Value) -> f64 {
    v.as_f64()
        .filter(|n| n.is_finite() && *n > 0.)
        .unwrap_or(9007199254740991.)
}
fn member_order(a: &Value, b: &Value) -> std::cmp::Ordering {
    order_index(&a["discNumber"])
        .total_cmp(&order_index(&b["discNumber"]))
        .then(order_index(&a["trackNumber"]).total_cmp(&order_index(&b["trackNumber"])))
        .then_with(|| FILE_ORDER.compare(&text(a, "fileName"), &text(b, "fileName")))
        .then_with(|| title_order(&text(a, "title"), &text(b, "title")))
}
pub(crate) fn groups(
    conn: &Connection,
    kind: Kind,
    cancel: Option<&AtomicBool>,
) -> DbResult<Vec<Item>> {
    if kind == Kind::Playlists {
        let mut stmt=conn.prepare("SELECT p.id,p.name,count(i.entry_id) FROM playlists p LEFT JOIN playlist_items i ON i.playlist_id=p.id WHERE p.kind != 'aggregate' GROUP BY p.id ORDER BY p.rowid")?;
        return Ok(stmt.query_map([],|r|Ok(Item{summary:json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"cover":null,"trackCount":r.get::<_,i64>(2)?}),members:Vec::new()}))?.collect::<Result<Vec<_>,_>>()?);
    }
    let mut read=conn.prepare("SELECT t.rowid_seq,t.id,t.title,t.artist,t.album,t.album_artist,coalesce(json_extract(e.source_payload_json,'$.albumId'),CASE WHEN t.album_key LIKE 'id:%' THEN substr(t.album_key,4) END),t.portable_path,t.file_name,t.cover_ref,t.disc_number,t.track_number,json_extract(e.source_payload_json,'$.dir'),json_extract(e.source_payload_json,'$.coverSource'),json_extract(e.source_payload_json,'$.artists'),json_extract(e.source_payload_json,'$.identityTags') FROM tracks t LEFT JOIN track_ext e ON e.track_id=t.id ORDER BY t.rowid_seq")?;
    let mut rows = read.query([])?;
    let mut records = Vec::new();
    let mut aliases = HashMap::new();
    let mut evidence = HashMap::new();
    while let Some(r) = rows.next()? {
        cancelled(cancel)?;
        let t = json!({"id":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"artist":r.get::<_,String>(3)?,"album":r.get::<_,String>(4)?,"albumArtist":r.get::<_,String>(5)?,"albumId":r.get::<_,Option<String>>(6)?,"filePath":r.get::<_,String>(7)?,"fileName":r.get::<_,String>(8)?,"cover":r.get::<_,Option<String>>(9)?,"discNumber":r.get::<_,Option<i64>>(10)?,"trackNumber":r.get::<_,Option<i64>>(11)?,"dir":r.get::<_,Option<String>>(12)?,"coverSource":r.get::<_,Option<String>>(13)?,"artists":r.get::<_,Option<String>>(14)?.map(|s|serde_json::from_str::<Value>(&s)).transpose()?,"identityTags":r.get::<_,Option<String>>(15)?.map(|s|serde_json::from_str::<Value>(&s)).transpose()?});
        records.push((r.get::<_, i64>(0)?, t));
    }
    if kind == Kind::Albums {
        let mut keys = Vec::new();
        let mut first_covers = HashMap::new();
        for (_, t) in &records {
            let key = album_key(t);
            if !first_covers.contains_key(&key) {
                keys.push(key.clone());
                first_covers.insert(key.clone(), String::new());
            }
            if first_covers[&key].is_empty() {
                let cover = cover_identity(t);
                if !cover.is_empty() {
                    first_covers.insert(key, cover);
                }
            }
        }
        for key in keys {
            let cover = &first_covers[&key];
            let ev = if key.starts_with("dir:") && !cover.is_empty() {
                format!("{cover}\u{1f}{}", key.rsplit('\u{1f}').next().unwrap())
            } else {
                String::new()
            };
            let canonical = if ev.is_empty() {
                key.clone()
            } else {
                evidence.entry(ev).or_insert_with(|| key.clone()).clone()
            };
            aliases.insert(key, canonical);
        }
    }
    let mut grouped: Vec<Group> = Vec::new();
    let mut indices = HashMap::new();
    let mut member_sort = HashMap::new();
    for (seq, t) in records {
        if kind == Kind::Albums {
            member_sort.insert(text(&t, "id"), (seq, t.clone()));
        }
        let targets = if kind == Kind::Albums {
            let key = album_key(&t);
            vec![aliases.get(&key).cloned().unwrap_or(key)]
        } else {
            artist_names(&t)
        };
        for id in targets {
            let index=*indices.entry(id.clone()).or_insert_with(||{
                let index=grouped.len();grouped.push(Group{item:Item{summary:json!({"id":id,"name":if kind==Kind::Albums {let name=text(&t,"album");if name.is_empty(){"未知专辑".into()}else{name}}else{id.clone()},"cover":null,"trackCount":0}),members:Vec::new()},owners:HashSet::new(),artists:HashSet::new(),first:t.clone(),first_seq:seq,cover_seq:None,cover_track:None,names:HashSet::new()});index
            });
            let g = &mut grouped[index];
            g.item.members.push(text(&t, "id"));
            g.owners.insert(text(&t, "albumArtist").trim().into());
            g.artists.insert(text(&t, "artist").trim().into());
            g.names.insert(text(&t, "album"));
            if t["cover"].as_str().is_some_and(|s| !s.is_empty())
                && (g.cover_seq.is_none()
                    || (kind == Kind::Albums
                        && g.cover_track.as_ref().is_some_and(|old| {
                            member_order(&t, old)
                                .then(seq.cmp(&g.cover_seq.unwrap()))
                                .is_lt()
                        })))
            {
                g.item.summary["cover"] = t["cover"].clone();
                g.cover_seq = Some(seq);
                g.cover_track = Some(t.clone());
            }
            if kind == Kind::Albums
                && member_order(&t, &g.first)
                    .then(seq.cmp(&g.first_seq))
                    .is_lt()
            {
                g.first = t.clone();
                g.first_seq = seq;
            }
        }
    }
    Ok(grouped
        .into_iter()
        .map(|mut g| {
            g.item.summary["trackCount"] = g.item.members.len().into();
            if kind == Kind::Albums {
                g.item.members.sort_by(|a, b| {
                    let a = &member_sort[a];
                    let b = &member_sort[b];
                    member_order(&a.1, &b.1).then(a.0.cmp(&b.0))
                });
                g.item.summary["artist"] = owner(&g.owners, &g.artists).into();
                if g.names.len() > 1 {
                    let name = text(&g.first, "album");
                    g.item.summary["name"] = if name.is_empty() {
                        "未知专辑".into()
                    } else {
                        name.into()
                    };
                }
            } else {
                g.item.summary["musicSize"] = g.item.members.len().into();
                let cover = g
                    .item
                    .summary
                    .as_object_mut()
                    .unwrap()
                    .remove("cover")
                    .unwrap();
                g.item.summary["picUrl"] = cover;
                g.item.summary.as_object_mut().unwrap().remove("trackCount");
            }
            g.item
        })
        .collect())
}
/// Each instance is bound to one database. Query changes and deep pages reuse the
/// sorted collection headers and memberships; a new SQLite revision replaces one kind.
pub struct CollectionIndexCache {
    db: TwilightDb,
    snapshots: parking_lot::Mutex<HashMap<Kind, Arc<SearchIndex>>>,
}
struct IndexedItem {
    item: Arc<Item>,
    search_text: String,
}
struct SearchIndex {
    revision: i64,
    rows: Vec<IndexedItem>,
    spelling: OnceLock<Index>,
}
impl CollectionIndexCache {
    pub fn new(db: TwilightDb) -> Self {
        Self {
            db,
            snapshots: Default::default(),
        }
    }
    fn index(&self, kind: Kind, cancel: Option<&AtomicBool>) -> DbResult<Arc<SearchIndex>> {
        self.db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let revision = get_browse_revision_conn(&tx, kind.revision_scope())?;
            if let Some(index) = self
                .snapshots
                .lock()
                .get(&kind)
                .filter(|index| index.revision == revision)
                .cloned()
            {
                return Ok(index);
            }
            let mut groups = groups(&tx, kind, cancel)?;
            tx.commit()?;
            if kind != Kind::Playlists {
                groups.sort_by(|a, b| {
                    title_order(&text(&a.summary, "name"), &text(&b.summary, "name"))
                        .then_with(|| title_order(&text(&a.summary, "id"), &text(&b.summary, "id")))
                });
            }
            let mut rows = Vec::with_capacity(groups.len());
            for item in groups {
                cancelled(cancel)?;
                let name = text(&item.summary, "name");
                let search_text = if kind == Kind::Albums {
                    let artist = text(&item.summary, "artist");
                    [
                        normalize(&name),
                        crate::pinyin::get_pinyin_initials(&name),
                        normalize(&artist),
                        crate::pinyin::get_pinyin_initials(&artist),
                    ]
                    .join("\0")
                } else {
                    normalize(&name)
                };
                rows.push(IndexedItem {
                    item: Arc::new(item),
                    search_text,
                });
            }
            let index = Arc::new(SearchIndex {
                revision,
                rows,
                spelling: OnceLock::new(),
            });
            let mut snapshots = self.snapshots.lock();
            // An older concurrent read may finish last. It can serve its own
            // snapshot but must not evict the current revision.
            if snapshots
                .get(&kind)
                .is_none_or(|prev| prev.revision <= revision)
            {
                snapshots.insert(kind, index.clone());
            }
            Ok(index)
        })
    }

    /// Resolve canonical membership, including aliases across album folders and individual credits.
    pub fn resolve(&self, kind: Kind, id: &str) -> DbResult<(i64, Arc<Item>)> {
        let index = self.index(kind, None)?;
        let row = index
            .rows
            .iter()
            .find(|r| r.item.summary["id"].as_str() == Some(id))
            .ok_or_else(|| DbError::NotFound("本地集合已不存在".into()))?;
        Ok((index.revision, row.item.clone()))
    }

    /// Full-catalog pagination keeps the established collection identities and
    /// natural label order. Empty search deliberately remains empty in `page`.
    pub fn catalog_page(&self, kind: Kind, offset: usize, limit: usize) -> DbResult<Page> {
        if !(1..=100).contains(&limit) {
            return Err(DbError::invalid_arg("集合分页无效"));
        }
        let index = self.index(kind, None)?;
        let mut rows: Vec<_> = index.rows.iter().map(|r|r.item.clone()).collect();
        if kind != Kind::Playlists {
            rows.sort_by(|a,b| FILE_ORDER.compare(&text(&a.summary,"name"), &text(&b.summary,"name"))
                .then_with(|| title_order(&text(&a.summary,"name"), &text(&b.summary,"name")))
                .then_with(|| title_order(&text(&a.summary,"id"), &text(&b.summary,"id"))));
        }
        Ok(Page { total:rows.len(), items:rows.into_iter().skip(offset).take(limit).collect(),
            revision:index.revision,offset,kind })
    }
    /// Links from a legacy local grid or a track menu can use an unmerged album key.
    /// Resolve that exact key through one member; never disambiguate by album title.
    pub fn resolve_album_link(&self, id: &str) -> DbResult<(i64, Arc<Item>)> {
        use rusqlite::OptionalExtension;
        let index = self.index(Kind::Albums, None)?;
        if let Some(row) = index.rows.iter().find(|r| r.item.summary["id"] == id) {
            return Ok((index.revision, row.item.clone()));
        }
        let member = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT id FROM tracks WHERE album_key=?1 ORDER BY rowid_seq LIMIT 1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
        })?;
        let item = member
            .and_then(|m| index.rows.iter().find(|r| r.item.members.contains(&m)))
            .ok_or_else(|| DbError::NotFound("本地专辑已不存在".into()))?;
        Ok((index.revision, item.item.clone()))
    }
    pub fn page(
        &self,
        kind: Kind,
        query: &str,
        offset: usize,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> DbResult<Page> {
        if !(1..=100).contains(&limit) {
            return Err(DbError::invalid_arg("搜索分页无效"));
        }
        cancelled(cancel)?;
        let index = self.index(kind, cancel)?;
        let terms = query
            .split_whitespace()
            .map(normalize)
            .filter(|q| !q.is_empty())
            .collect::<Vec<_>>();
        let search = |terms: &[String], query: &str| -> DbResult<(usize, Vec<Arc<Item>>)> {
            let mut items = Vec::new();
            let mut total = 0;
            if !terms.is_empty() {
                for row in &index.rows {
                    cancelled(cancel)?;
                    let found = if kind == Kind::Albums {
                        terms.iter().all(|q| row.search_text.contains(q))
                    } else {
                        row.search_text.contains(query)
                    };
                    if found {
                        if total >= offset && items.len() < limit {
                            items.push(row.item.clone());
                        }
                        total += 1;
                    }
                }
            }
            Ok((total, items))
        };
        let (mut total, mut items) = search(&terms, &normalize(query))?;
        if kind != Kind::Playlists && total == 0 && terms.iter().any(|t| tolerance(t) > 0) {
            if index.spelling.get().is_none() {
                let mut words = Index::default();
                for row in &index.rows {
                    cancelled(cancel)?;
                    words.add_text(&text(&row.item.summary, "name"), 3);
                    words.add_text(&text(&row.item.summary, "artist"), 2);
                }
                let _ = index.spelling.set(words);
            }
            if let Some(corrected) = index.spelling.get().and_then(|s| s.suggest(query)) {
                (total, items) = search(&corrected.tokens, &normalize(&corrected.corrected_query))?;
            }
        }
        Ok(Page {
            items,
            total,
            revision: index.revision,
            offset,
            kind,
        })
    }
}

pub fn page(
    db: &TwilightDb,
    kind: Kind,
    query: &str,
    offset: usize,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> DbResult<Page> {
    CollectionIndexCache::new(db.clone()).page(kind, query, offset, limit, cancel)
}
pub fn confirm(db: &TwilightDb, kind: Kind, revision: i64) -> DbResult<()> {
    db.read(|conn| {
        let actual = get_browse_revision_conn(conn, kind.revision_scope())?;
        if actual != revision {
            return Err(DbError::StaleRevision {
                expected: revision,
                actual,
            });
        }
        Ok(())
    })
}
pub fn tracks(
    db: &TwilightDb,
    page: &Page,
    id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<Vec<(TrackRecord, Value)>> {
    let item = page
        .items
        .iter()
        .find(|i| i.summary["id"] == id)
        .ok_or_else(|| DbError::NotFound("搜索结果已不存在".into()))?;
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let actual = get_browse_revision_conn(&tx, page.kind.revision_scope())?;
        if actual != page.revision {
            return Err(DbError::StaleRevision {
                expected: page.revision,
                actual,
            });
        }
        let mut records = Vec::new();
        for id in item.members.iter().skip(offset).take(limit) {
            let track = get_track_by_id_conn(&tx, id)?
                .ok_or_else(|| DbError::NotFound("歌曲已移除".into()))?;
            let value = crate::music_search::track_data(&tx, &track)?;
            records.push((track, value));
        }
        tx.commit()?;
        Ok(records)
    })
}
