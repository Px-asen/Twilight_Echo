//! Native projection of the per-album LibraryViewState used by SongList.
use crate::{DbError, DbResult, TwilightDb, library::SortDirection};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlbumSort {
    Playlist,
    Title,
    Artist,
    Album,
    #[default]
    TrackNumber,
    Duration,
    Format,
    SampleRate,
    AddedAt,
    LastPlayed,
}
impl AlbumSort {
    pub const ALL: [Self; 10] = [
        Self::Playlist,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::TrackNumber,
        Self::Duration,
        Self::Format,
        Self::SampleRate,
        Self::AddedAt,
        Self::LastPlayed,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Playlist => "歌单顺序",
            Self::Title => "标题",
            Self::Artist => "歌手",
            Self::Album => "专辑",
            Self::TrackNumber => "曲目号",
            Self::Duration => "时长",
            Self::Format => "格式",
            Self::SampleRate => "采样率",
            Self::AddedAt => "加入时间",
            Self::LastPlayed => "最近播放",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlbumFilters {
    pub lossless: bool,
    pub dsd: bool,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub folder: Option<String>,
    pub provider: Option<String>,
}
impl AlbumFilters {
    pub fn count(&self) -> usize {
        [
            self.lossless,
            self.dsd,
            self.sample_rate.is_some(),
            self.bit_depth.is_some(),
            self.folder.is_some(),
            self.provider.is_some(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlbumViewState {
    pub sort_key: AlbumSort,
    pub sort_direction: SortDirection,
    pub filters: AlbumFilters,
}

impl AlbumViewState {
    pub fn playlist_default() -> Self {
        Self {
            sort_key: AlbumSort::Playlist,
            ..Self::default()
        }
    }
    pub fn read_playlist(db: &TwilightDb, name: &str) -> DbResult<Self> {
        let key = format!("playlists:playlist:{name}");
        if let Some((_, json)) = crate::personal::get_app_kv_domain(db, &key)? {
            return Ok(serde_json::from_str(&json)?);
        }
        if let Some((_, json)) =
            crate::personal::get_app_kv_domain(db, "twilight-echo:library-view-preferences:v2")?
        {
            let document: serde_json::Value = serde_json::from_str(&json)?;
            if let Some(value) = document.get(&key) {
                return Ok(Self::normalize_playlist(value));
            }
        }
        Ok(Self::playlist_default())
    }
    pub fn save_playlist(&self, db: &TwilightDb, name: &str) -> DbResult<()> {
        self.save_domain(db, &format!("playlists:playlist:{name}"))
    }
    pub fn normalize_playlist(value: &serde_json::Value) -> Self {
        let mut state = Self::playlist_default();
        if let Ok(sort) = serde_json::from_value(value["sortKey"].clone()) {
            state.sort_key = sort;
        }
        if value["sortDirection"] == "desc" {
            state.sort_direction = SortDirection::Desc;
        }
        let f = &value["filters"];
        state.filters = AlbumFilters {
            lossless: f["lossless"] == true,
            dsd: f["dsd"] == true,
            sample_rate: f["sampleRate"].as_i64().filter(|v| *v > 0),
            bit_depth: f["bitDepth"].as_i64().filter(|v| *v > 0),
            folder: f["folder"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
            provider: f["provider"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
        };
        state
    }
    pub fn catalog_default() -> Self {
        Self {
            sort_key: AlbumSort::Title,
            ..Self::default()
        }
    }
    pub fn read_catalog(db: &TwilightDb) -> DbResult<Self> {
        match crate::personal::get_app_kv_domain(db, "allSongs:")? {
            Some((_, json)) => Ok(serde_json::from_str(&json)?),
            None => Ok(Self::catalog_default()),
        }
    }
    pub fn read_folder(db: &TwilightDb, path: &str) -> DbResult<Self> {
        match crate::personal::get_app_kv_domain(
            db,
            &format!("folders:folder:{}", crate::folder_browse::key(path)),
        )? {
            Some((_, json)) => Ok(serde_json::from_str(&json)?),
            None => Ok(Self::catalog_default()),
        }
    }
    pub fn save_folder(&self, db: &TwilightDb, path: &str) -> DbResult<()> {
        self.save_domain(
            db,
            &format!("folders:folder:{}", crate::folder_browse::key(path)),
        )
    }
    pub fn save_catalog(&self, db: &TwilightDb) -> DbResult<()> {
        self.save_domain(db, "allSongs:")
    }
    pub fn read(db: &TwilightDb, id: &str) -> DbResult<Self> {
        let Some((_, data)) =
            crate::personal::get_app_kv_domain(db, &format!("albums:album:{id}"))?
        else {
            return Ok(Self::default());
        };
        Ok(serde_json::from_str(&data)?)
    }
    pub fn save(&self, db: &TwilightDb, id: &str) -> DbResult<()> {
        self.save_domain(db, &format!("albums:album:{id}"))
    }
    fn save_domain(&self, db: &TwilightDb, key: &str) -> DbResult<()> {
        if self.filters.sample_rate.is_some_and(|v| v <= 0)
            || self.filters.bit_depth.is_some_and(|v| v <= 0)
        {
            return Err(DbError::invalid_arg("筛选值必须是正整数"));
        }
        let data = serde_json::to_string(self)?;
        db.write(|tx|{tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO UPDATE SET revision=revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at",rusqlite::params![key,data,crate::library::now_epoch_ms()])?;Ok(())})
    }
}

pub(crate) enum ValueOrder {
    Integer(i64),
    Number(f64),
    Text(String),
    Track(i64, i64, String, String),
}
impl ValueOrder {
    pub fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Integer(a), Self::Integer(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => crate::logical_tracks::title_order(a, b),
            (Self::Track(d, n, f, t), Self::Track(e, m, g, u)) => d
                .cmp(e)
                .then_with(|| n.cmp(m))
                .then_with(|| crate::collection_search::FILE_ORDER.compare(f, g))
                .then_with(|| crate::logical_tracks::title_order(t, u)),
            _ => unreachable!("one sort column per query"),
        }
    }
}
pub(crate) fn folder_key(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p: &&str| !p.ends_with(':')) => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let prefix = if path.starts_with("//") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    format!("{prefix}{}", parts.join("/")).to_lowercase()
}
pub(crate) fn last_played(
    conn: &rusqlite::Connection,
) -> DbResult<std::collections::HashMap<String, i64>> {
    let mut stmt=conn.prepare("SELECT last_played_at, json_extract(track_snapshot_json,'$.id'), source_ids_json FROM listening_track_stats ORDER BY rowid")?;
    let mut rows = stmt.query([])?;
    let mut out = std::collections::HashMap::new();
    while let Some(r) = rows.next()? {
        let stamp = r.get::<_, i64>(0)?;
        if let Some(id) = r.get::<_, Option<String>>(1)? {
            out.insert(id, stamp);
        }
        let ids: Vec<serde_json::Value> = serde_json::from_str(&r.get::<_, String>(2)?)?;
        for item in ids {
            if let Some(id) = item["trackId"].as_str() {
                out.insert(id.to_owned(), stamp);
            }
        }
    }
    let mut native = conn.prepare("SELECT track_id,played_at FROM album_native_last_played")?;
    for row in native.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (id, time) = row?;
        out.entry(id)
            .and_modify(|stamp| *stamp = (*stamp).max(time))
            .or_insert(time);
    }
    Ok(out)
}

/// Same compact quality label as SongList: FLAC · 44.1 kHz · 24 bit.
pub fn quality_label(format: &str, rate: Option<i64>, depth: Option<i64>) -> String {
    let mut parts = Vec::new();
    if !format.trim().is_empty() {
        parts.push(format.trim().to_uppercase());
    }
    if let Some(hz) = rate.filter(|n| *n > 0) {
        parts.push(if hz % 1000 == 0 {
            format!("{} kHz", hz / 1000)
        } else {
            format!("{:.1} kHz", hz as f64 / 1000.)
        });
    }
    if let Some(bits) = depth.filter(|n| *n > 0) {
        parts.push(format!("{bits} bit"));
    }
    parts.join(" · ")
}
