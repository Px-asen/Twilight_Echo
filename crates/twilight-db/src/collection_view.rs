//! Persisted album/artist collection queries. Filters select whole collections.
use crate::{DbResult, TwilightDb, library::LibraryCollectionSummary};
use rusqlite::{functions::FunctionFlags, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Albums,
    Artists,
}
impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Albums => "albums",
            Self::Artists => "artists",
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    NameAsc,
    NameDesc,
    AddedNewest,
    AddedOldest,
}
impl Sort {
    pub const ALL: [Self; 4] = [
        Self::NameAsc,
        Self::NameDesc,
        Self::AddedNewest,
        Self::AddedOldest,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::NameAsc => "name-asc",
            Self::NameDesc => "name-desc",
            Self::AddedNewest => "added-newest",
            Self::AddedOldest => "added-oldest",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "名称 A-Z",
            Self::NameDesc => "名称 Z-A",
            Self::AddedNewest => "添加时间：最新优先",
            Self::AddedOldest => "添加时间：最旧优先",
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub sort: Sort,
    pub genre: Option<String>,
}
impl State {
    pub fn read(db: &TwilightDb, kind: Kind) -> DbResult<Self> {
        Ok(
            match crate::personal::get_app_kv_domain(
                db,
                &format!("library-collection-view:{}", kind.key()),
            )? {
                Some((_, data)) => serde_json::from_str(&data)?,
                None => Self::default(),
            },
        )
    }
    pub fn save(&self, db: &TwilightDb, kind: Kind) -> DbResult<()> {
        let mut state = self.clone();
        state.genre = state
            .genre
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let data = serde_json::to_string(&state)?;
        db.write(|tx| {
            tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO UPDATE SET revision=revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at",
                params![format!("library-collection-view:{}", kind.key()), data, crate::library::now_epoch_ms()])?;
            Ok(())
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub summary: LibraryCollectionSummary,
    pub added_at: i64,
    pub release_date: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub kind: Kind,
    pub state: State,
    pub search: String,
    pub items: Vec<Item>,
    pub genres: Vec<String>,
}

pub fn query(
    db: &TwilightDb,
    kind: Kind,
    state: &State,
    search: &str,
    separators: &str,
) -> DbResult<Snapshot> {
    let q = crate::search::normalize_search_text(search);
    let genre = state.genre.as_deref().unwrap_or("").trim().to_lowercase();
    db.read(|c| {
        c.create_scalar_function("te_collection_genre", 3, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
            let raw = ctx.get::<String>(0)?;
            let wanted = ctx.get::<String>(1)?;
            let separators = ctx.get::<String>(2)?;
            let values = crate::identity::split_genre_values_with_separators(&raw, &separators);
            Ok(wanted.is_empty() || values.iter().any(|s| s.trim().to_lowercase() == wanted)
                || (values.is_empty() && wanted == "未知流派"))
        })?;
        // Search and genre may match different members of one album. Keep its original
        // member count and latest-added value when the collection itself qualifies.
        // Guard the genre function inside MAX so an empty filter skips it for every member.
        let select = match kind {
            Kind::Albums => "SELECT a.album_key,a.title,a.album_artist,a.track_count,1,a.total_duration,a.cover_ref,a.index_letter,MAX(t.added_at),a.release_date,
                MAX(CASE WHEN ?1='' THEN 1 ELSE instr(t.search_norm_text,?1)>0 OR instr(te_folder_search_key(t.portable_path),?1)>0 END),
                MAX(CASE WHEN ?2='' THEN 1 ELSE te_collection_genre(t.genre,?2,?3) END) FROM albums a JOIN tracks t ON t.album_key=a.album_key GROUP BY a.album_key ORDER BY a.sort_title_blob,a.album_key",
            Kind::Artists => "SELECT a.artist_key,a.name,'',a.track_count,a.album_count,COALESCE(SUM(t.duration),0),a.cover_ref,a.index_letter,MAX(t.added_at),NULL,
                MAX(CASE WHEN ?1='' THEN 1 ELSE instr(t.search_norm_text,?1)>0 OR instr(te_folder_search_key(t.portable_path),?1)>0 END),
                MAX(CASE WHEN ?2='' THEN 1 ELSE te_collection_genre(t.genre,?2,?3) END) FROM artists a JOIN (SELECT DISTINCT track_id,artist_key FROM track_artist_credits) r ON r.artist_key=a.artist_key JOIN tracks t ON t.id=r.track_id GROUP BY a.artist_key ORDER BY a.sort_name_blob,a.artist_key",
        };
        let mut stmt = c.prepare_cached(select)?;
        let rows = stmt.query_map(params![q, genre, separators], |r| Ok((Item {
            summary: LibraryCollectionSummary { key:r.get(0)?, name:r.get(1)?, subtitle:r.get(2)?, track_count:r.get(3)?, album_count:r.get(4)?, total_duration:r.get(5)?, cover_ref:r.get(6)?, index_letter:r.get(7)? },
            added_at:r.get(8)?, release_date:r.get(9)?,
        }, r.get::<_,bool>(10)?, r.get::<_,bool>(11)?)))?;
        let mut items = Vec::new();
        for row in rows {
            let (item, member_match, genre_match) = row?;
            let label_match = [&item.summary.name, &item.summary.subtitle].into_iter().any(|s|
                crate::search::normalize_search_text(s).contains(&q) || crate::pinyin::get_pinyin_initials(s).contains(&q));
            if genre_match && (q.is_empty() || member_match || label_match) { items.push(item); }
        }
        items.sort_by(|a,b| {
            let name = crate::collection_search::FILE_ORDER.compare(&a.summary.name, &b.summary.name);
            let order = match state.sort {
                Sort::NameAsc => name,
                Sort::NameDesc => name.reverse(),
                Sort::AddedNewest => b.added_at.cmp(&a.added_at).then(name),
                Sort::AddedOldest => a.added_at.cmp(&b.added_at).then(name),
            };
            order.then_with(|| a.summary.key.cmp(&b.summary.key))
        });
        let mut names = BTreeMap::new();
        let mut genres_stmt = c.prepare_cached("SELECT DISTINCT genre FROM tracks")?;
        for row in genres_stmt.query_map([], |r| r.get::<_,String>(0))? {
            let values = crate::identity::split_genre_values_with_separators(&row?, separators);
            for value in if values.is_empty() { vec!["未知流派".into()] } else { values } {
                let normalized = value.trim().to_lowercase();
                if genre.is_empty() || normalized.contains(&genre) { names.entry(normalized).or_insert(value); }
            }
        }
        let mut genres:Vec<String> = names.into_values().collect();
        genres.sort_by(|a,b| crate::collection_search::FILE_ORDER.compare(a,b));
        genres.truncate(50);
        Ok(Snapshot { kind, state: state.clone(), search: search.into(), items, genres })
    })
}
