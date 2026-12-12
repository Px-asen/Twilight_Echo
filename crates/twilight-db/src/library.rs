//! Track, file, CUE sheet, album/artist collection CRUD, 100k+ virtualized
//! `QueryWindowSnapshot` paging with 200-row LRU caching, and `SelectionLeaseManager`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rusqlite::{
    Connection, OptionalExtension, Transaction, params, params_from_iter, types::Value,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::identity::{
    can_share_logical_track, compute_stable_hex_id, get_album_identity, get_logical_track_key,
    get_recording_identity_key, normalize_portable_library_path,
    recording_version_hint, reverse_playlist_path,
};
use crate::pinyin::{build_zh_sort_key, collection_index_letter, get_pinyin_initials};
use crate::pool::TwilightDb;
use crate::search::{
    PreparedSearchFields, PreparedSearchQuery, normalize_search_text,
    query_search_candidate_rowids, score_prepared_search_relevance,
};

/// Default page size matching `LIBRARY_PAGE_SIZE = 200`.
pub const LIBRARY_PAGE_SIZE: usize = 200;
/// Maximum allowed hydration window matching `LIBRARY_MAX_PAGE_SIZE = 1000`.
pub const LIBRARY_MAX_PAGE_SIZE: usize = 1000;
/// Maximum concurrent selection lease sessions matching `MAX_SESSIONS = 4`.
pub const SELECTION_MAX_SESSIONS: usize = 4;
/// Default selection lease lifetime matching `LEASE_MS = 120_000`.
pub const SELECTION_LEASE_TTL_MS: u64 = 120_000;
/// Maximum stored disjoint selection ranges per lease matching `4096`.
pub const SELECTION_MAX_RANGES: usize = 4096;

/// Sort field selector for [`LibraryQuery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibrarySort {
    /// Track title (`sort_title_blob` under `zh-Hans-CN` numeric collation).
    #[default]
    Title,
    /// Artist -> Album -> Disc -> Track.
    Artist,
    /// Album -> Disc -> Track.
    Album,
    /// Track duration in seconds.
    Duration,
    /// Audio sample rate (Hz).
    SampleRate,
    /// Recently added (`added_at`).
    AddedAt,
    /// Recently played (`last_played_at`).
    LastPlayed,
    /// Total play count (`play_count`).
    PlayCount,
    /// File insertion / `rowid_seq` order.
    RowOrder,
}

/// Sort direction selector for [`LibraryQuery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortDirection {
    /// Ascending order.
    #[default]
    Asc,
    /// Descending order.
    Desc,
}

/// Filter + sort specification for building a [`QueryWindowSnapshot`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQuery {
    /// Free-text search query (trigram FTS5 + `instr` 1-2 char fallback + BM25 re-ranking).
    pub search: Option<String>,
    /// Filter to tracks crediting `artist_key`.
    pub artist_key: Option<String>,
    /// Filter to tracks belonging to `album_key`.
    pub album_key: Option<String>,
    /// Exact tag value after splitting, matching the original `LibraryQuery.genre`.
    pub genre: Option<String>,
    /// Effective separators for genre filtering; omitted uses the original defaults.
    pub genre_separators: Option<String>,
    /// Filter by directory prefix or exact directory path.
    pub dir_path: Option<String>,
    /// Folder collection scope. An empty root list selects direct members only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_roots: Option<Vec<String>>,
    /// Filter by source provider (`local`, `ncm`, `webdav`, etc.).
    pub source: Option<String>,
    /// Require `is_favorite = 1`.
    pub favorites_only: bool,
    /// Require `is_hi_res = 1`.
    pub hi_res_only: bool,
    /// Require `is_lossless = 1`.
    pub lossless_only: bool,
    /// Minimum star/step rating (`1..=10`).
    pub min_rating: Option<i64>,
    /// Require assignment to `tag_id` in `personal_tag_assignments`.
    pub tag_id: Option<String>,
    /// Filter to a single A-Z/# index letter.
    pub letter: Option<char>,
    /// Sort column.
    pub sort: LibrarySort,
    /// Sort direction.
    pub direction: SortDirection,
    /// Track ID to locate inside the snapshot (`anchor_index`).
    pub anchor_id: Option<String>,
}

/// Input payload for upserting a physical audio file record.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalFileInput {
    /// Stable file key (derived from normalized path if empty).
    pub file_key: String,
    /// Owning library root ID, if any.
    pub root_id: Option<String>,
    /// Raw filesystem path.
    pub abs_path: String,
    /// File byte size.
    pub size: i64,
    /// Last modification timestamp in epoch milliseconds.
    pub mtime_ms: i64,
    /// Optional content / audio stream hash.
    pub content_hash: Option<String>,
    /// ReplayGain track gain (dB).
    pub replaygain_track_db: Option<f64>,
    /// ReplayGain album gain (dB).
    pub replaygain_album_db: Option<f64>,
    /// Integrated LUFS loudness.
    pub lufs_integrated: Option<f64>,
    /// True peak (dBTP).
    pub true_peak_db: Option<f64>,
    /// Dynamic range score.
    pub dynamic_range: Option<f64>,
    /// Timestamp when file was detected missing (`None` when present).
    pub missing_since: Option<i64>,
}

/// Input payload for upserting a parsed `.cue` sheet.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueSheetInput {
    /// Stable cue sheet key.
    pub cue_key: String,
    /// Linked audio `physical_files.file_key`, if resolved.
    pub audio_file_key: Option<String>,
    /// Normalized CUE sheet file path.
    pub cue_path: String,
    /// Last modification timestamp (ms).
    pub cue_mtime_ms: i64,
    /// SHA-256 / content digest of the CUE file.
    pub cue_hash: String,
    /// Detected text encoding (`utf-8`, `gb18030`, `shift_jis`, etc.).
    pub encoding: String,
    /// JSON metadata extracted from CUE header (`PERFORMER`, `TITLE`, `REM DATE`, etc.).
    pub raw_meta_json: String,
    /// Number of virtual tracks parsed from this CUE sheet.
    pub track_count: i64,
}

/// Input payload for inserting or updating a track record in `tracks` + `track_ext`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInput {
    /// Globally unique track identifier (`local:...`, `local:cue:...`, `ncm:...`, etc.).
    pub id: String,
    /// Linked `physical_files.file_key`.
    pub file_key: String,
    /// Source provider (`local`, `ncm`, `webdav`, etc.).
    pub source: String,
    /// Provider-native external ID (for streaming tracks).
    pub source_track_id: Option<String>,
    /// Track title.
    pub title: String,
    /// Display artist string.
    pub artist: String,
    /// Album title.
    pub album: String,
    /// Album artist string.
    pub album_artist: String,
    /// Optional explicit album ID from metadata tags or external source.
    pub album_id: Option<String>,
    /// Comma/semicolon separated genre tags.
    pub genre: String,
    /// Composer metadata.
    pub composer: String,
    /// Release year.
    pub year: Option<i64>,
    /// Normalized release date (`YYYY`, `YYYY-MM`, or `YYYY-MM-DD`).
    pub release_date: Option<String>,
    /// Track index within disc.
    pub track_number: Option<i64>,
    /// Disc number.
    pub disc_number: Option<i64>,
    /// Duration in seconds.
    pub duration: f64,
    /// Audio sample rate in Hz.
    pub sample_rate: Option<i64>,
    /// Bit depth (e.g. `16`, `24`, `32`).
    pub bits_per_sample: Option<i64>,
    /// Audio channel count.
    pub channels: Option<i64>,
    /// Audio bitrate in kbps.
    pub bitrate: Option<i64>,
    /// Codec name (`FLAC`, `MP3`, `DSD`, `AAC`, etc.).
    pub codec: String,
    /// Whether codec is lossless.
    pub is_lossless: bool,
    /// Whether track qualifies as Hi-Res audio.
    pub is_hi_res: bool,
    /// CUE sheet foreign key if virtual CUE segment.
    pub cue_sheet_key: Option<String>,
    /// 1-based CUE track number.
    pub cue_track_no: Option<i64>,
    /// Virtual CUE start timestamp (seconds).
    pub cue_start_sec: Option<f64>,
    /// Virtual CUE end timestamp (seconds).
    pub cue_end_sec: Option<f64>,
    /// SACD ISO track number if sub-track.
    pub sacd_iso_track: Option<i64>,
    /// Filesystem path or virtual URI.
    pub file_path: String,
    /// Cached artwork handle (`cover:...` or path).
    pub cover_ref: Option<String>,
    /// Artwork source URL/provider.
    pub cover_source: Option<String>,
    /// Associated lyrics file path.
    pub lyrics_path: Option<String>,
    /// Added timestamp in epoch ms.
    pub added_at: i64,
    /// Play count mirror.
    pub play_count: i64,
    /// Last played timestamp in epoch ms.
    pub last_played_at: i64,
    /// Favorite flag mirror.
    pub is_favorite: bool,
    /// Rating steps mirror (`1..=10`).
    pub rating_steps: Option<i64>,
    /// Optional extended JSON payload blobs stored in `track_ext`.
    pub replaygain_json: Option<String>,
    /// Optional CUE extended metadata JSON.
    pub cue_meta_json: Option<String>,
    /// Optional external links JSON.
    pub external_urls_json: Option<String>,
    /// Optional arbitrary extra tag map JSON.
    pub extra_tags_json: Option<String>,
    /// Optional raw legacy/provider payload JSON preserved losslessly.
    pub source_payload_json: Option<String>,
}

/// Full hydrated track row read from `tracks`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRecord {
    /// Dense monotonic SQLite rowid (`rowid_seq`).
    pub rowid_seq: i64,
    /// Track unique ID.
    pub id: String,
    /// Physical file key.
    pub file_key: String,
    /// Optimistic CAS version counter.
    pub version: i64,
    /// Provider name (`local`, `ncm`, etc.).
    pub source: String,
    /// External provider ID.
    pub source_track_id: Option<String>,
    /// Logical track grouping key (`logic:<title>::<artist>`).
    pub logical_track_key: String,
    /// Recording identity key including version hint.
    pub recording_key: String,
    /// Version hint token (`live`, `remastered`, etc.).
    pub recording_version_hint: String,
    /// Canonical album key.
    pub album_key: String,
    /// Track title.
    pub title: String,
    /// Track artist display string.
    pub artist: String,
    /// Primary browse links in credit order. Computed from the same index as the artist page.
    #[serde(skip)]
    pub local_artist_links: Vec<(String, String)>,
    /// Album title.
    pub album: String,
    /// Album artist display string.
    pub album_artist: String,
    /// Genre string.
    pub genre: String,
    /// Composer string.
    pub composer: String,
    /// Release year.
    pub year: Option<i64>,
    /// Release date string.
    pub release_date: Option<String>,
    /// Track number.
    pub track_number: Option<i64>,
    /// Disc number.
    pub disc_number: Option<i64>,
    /// Duration (seconds).
    pub duration: f64,
    /// Sample rate (Hz).
    pub sample_rate: Option<i64>,
    /// Bits per sample.
    pub bits_per_sample: Option<i64>,
    /// Channel count.
    pub channels: Option<i64>,
    /// Bitrate (kbps).
    pub bitrate: Option<i64>,
    /// Codec label.
    pub codec: String,
    /// Lossless indicator.
    pub is_lossless: bool,
    /// Hi-res indicator.
    pub is_hi_res: bool,
    /// CUE sheet reference key.
    pub cue_sheet_key: Option<String>,
    /// CUE track number.
    pub cue_track_no: Option<i64>,
    /// CUE start second.
    pub cue_start_sec: Option<f64>,
    /// CUE end second.
    pub cue_end_sec: Option<f64>,
    /// SACD ISO track index.
    pub sacd_iso_track: Option<i64>,
    /// Forward-slash normalized path.
    pub portable_path: String,
    /// Parent directory path.
    pub dir_path: String,
    /// File name.
    pub file_name: String,
    /// Cached artwork handle.
    pub cover_ref: Option<String>,
    /// Artwork source URI.
    pub cover_source: Option<String>,
    /// Associated lyrics file path.
    pub lyrics_path: Option<String>,
    /// Browse index letter (`'A'..='Z'` or `'#'`).
    pub index_letter: String,
    /// Added timestamp (epoch ms).
    pub added_at: i64,
    /// Updated timestamp (epoch ms).
    pub updated_at: i64,
    /// Play count mirror.
    pub play_count: i64,
    /// Last played timestamp (epoch ms).
    pub last_played_at: i64,
    /// Favorite flag mirror.
    pub is_favorite: bool,
    /// Rating steps (`1..=10`) or `None`.
    pub rating_steps: Option<i64>,
}

/// Optimistic CAS metadata patch applied by `patch_track`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackPatch {
    /// Optional optimistic CAS `version` expectation (`StaleRevision` on mismatch).
    pub expected_version: Option<i64>,
    /// Updated title.
    pub title: Option<String>,
    /// Updated artist.
    pub artist: Option<String>,
    /// Updated album.
    pub album: Option<String>,
    /// Updated album artist.
    pub album_artist: Option<String>,
    /// Updated genre.
    pub genre: Option<String>,
    /// Updated composer.
    pub composer: Option<String>,
    /// Updated year.
    pub year: Option<Option<i64>>,
    /// Updated release date.
    pub release_date: Option<Option<String>>,
    /// Updated track number.
    pub track_number: Option<Option<i64>>,
    /// Updated disc number.
    pub disc_number: Option<Option<i64>>,
    /// Updated cover handle.
    pub cover_ref: Option<Option<String>>,
    /// Updated cover source.
    pub cover_source: Option<Option<String>>,
    /// Updated lyrics path.
    pub lyrics_path: Option<Option<String>>,
    /// Updated favorite state.
    pub is_favorite: Option<bool>,
    /// Updated rating steps (`1..=10` or `None`).
    pub rating_steps: Option<Option<i64>>,
}

/// A-Z / `#` jump offset inside a [`QueryWindowSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LetterOffset {
    /// Uppercase index letter (`A..Z` or `#`).
    pub letter: char,
    /// 0-based index into `QueryWindowSnapshot.rowids`.
    pub offset: usize,
    /// Number of items in this letter bucket.
    pub count: usize,
}

/// Immutable lightweight sorted row-ID snapshot for virtualized 100k+ UI lists.
#[derive(Debug, Clone)]
pub struct QueryWindowSnapshot {
    /// Ordered SQLite `rowid_seq` keys (8 bytes per track -> ~800 KB for 100k tracks).
    pub rowids: Arc<[i64]>,
    /// Total matched tracks (`rowids.len()`).
    pub total: usize,
    /// Aggregate duration in seconds across matched tracks.
    pub total_duration: f64,
    /// Position of `LibraryQuery::anchor_id` inside `rowids`, if present.
    pub anchor_index: Option<usize>,
    /// Precomputed A-Z/# jump offsets.
    pub letter_offsets: Vec<LetterOffset>,
    /// Current `library` browse revision at snapshot creation time.
    pub library_revision: i64,
}

/// Summary data only. Selections and queues require the complete [`QueryWindowSnapshot`].
#[derive(Debug)]
pub struct LibraryOverview {
    pub library_revision: i64,
    pub total: usize,
    pub total_duration: f64,
    pub tracks: Vec<TrackRecord>,
    pub added_tracks: Vec<TrackRecord>,
    /// `None` when the caller uses listening statistics instead of device history.
    pub device_recent: Option<Vec<TrackRecord>>,
}

/// Hydrated window slice of [`TrackRecord`]s for visible virtual rows.
#[derive(Debug, Clone)]
pub struct LibraryPage {
    /// Offset of `items[0]` inside the snapshot.
    pub offset: usize,
    /// Total snapshot size.
    pub total: usize,
    /// Hydrated tracks in exact snapshot order.
    pub items: Vec<TrackRecord>,
    /// Browse revision.
    pub library_revision: i64,
}

/// Paginated collection browse entry (`albums`, `artists`, `genres`, `folders`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCollectionSummary {
    /// Collection key (`album_key`, `artist_key`, genre slug/name, or normalized folder path).
    pub key: String,
    /// Primary display label.
    pub name: String,
    /// Secondary label (e.g. `album_artist`).
    pub subtitle: String,
    /// Track count in collection.
    pub track_count: i64,
    /// Album count (populated for artist collections).
    pub album_count: i64,
    /// Total duration in seconds.
    pub total_duration: f64,
    /// Artwork handle.
    pub cover_ref: Option<String>,
    /// Index letter (`A..Z` or `#`).
    pub index_letter: String,
}

/// Genre cards use the same counts as collection browsing and order by the
/// newest member, not a catalog dictionary edit or the first imported track.
pub fn genre_collections(
    db: &TwilightDb,
    separators: &str,
) -> DbResult<Vec<(LibraryCollectionSummary, i64)>> {
    db.read(|conn| read_genre_collections(conn, separators))
}

/// A slot is a track, not an image. The original genre mosaic samples the
/// newest library track IDs and resolves artwork after picking candidates.
pub fn recent_genre_cover_references(db: &TwilightDb, limit: usize) -> DbResult<Vec<Option<String>>> {
    db.read(|conn| {
        let mut query = conn.prepare_cached(
            "SELECT cover_ref FROM tracks ORDER BY added_at DESC, rowid_seq DESC LIMIT ?1",
        )?;
        Ok(query.query_map([limit], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?)
    })
}

fn read_genre_collections(
    conn: &rusqlite::Connection,
    separators: &str,
) -> DbResult<Vec<(LibraryCollectionSummary, i64)>> {
    #[derive(Default)]
    struct Group {
        label: String,
        count: i64,
        duration: f64,
        albums: HashSet<String>,
        latest: i64,
        cover: Option<String>,
    }
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT genre, duration, album_key, added_at, cover_ref FROM tracks ORDER BY rowid_seq",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        let duration: f64 = row.get(1)?;
        let album: String = row.get(2)?;
        let added: i64 = row.get(3)?;
        let cover: Option<String> = row.get(4)?;
        let mut genres = crate::identity::split_genre_values_with_separators(&raw, separators);
        if genres.is_empty() {
            genres.push("未知流派".into());
        }
        for name in genres {
            let group = groups.entry(name.to_lowercase()).or_default();
            if group.label.is_empty() {
                group.label = name;
            }
            group.count += 1;
            group.duration += duration.max(0.0);
            group.albums.insert(album.clone());
            group.latest = group.latest.max(added);
            if group.cover.is_none() {
                group.cover = cover.as_ref().filter(|value| !value.trim().is_empty()).cloned();
            }
        }
    }
    let mut result: Vec<_> = groups.into_values().map(|group| {
        let letter = collection_index_letter(&group.label).to_string();
        (LibraryCollectionSummary {
            key: group.label.clone(),
            name: group.label,
            subtitle: String::new(),
            track_count: group.count,
            album_count: group.albums.len() as i64,
            total_duration: group.duration,
            cover_ref: group.cover,
            index_letter: letter,
        }, group.latest)
    }).collect();
    result.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
    Ok(result)
}

/// Paginated response for collection browsing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCollectionPage {
    /// Page offset.
    pub offset: usize,
    /// Total collection items.
    pub total: usize,
    /// Collection entries.
    pub items: Vec<LibraryCollectionSummary>,
    /// A-Z/# section jump offsets.
    pub letter_offsets: Vec<LetterOffset>,
}

/// Duplicate match kind returned by library duplicate scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DuplicateKind {
    /// Same content hash (`physical_files.content_hash`).
    ExactHash,
    /// Same logical title+artist key with compatible duration (`<= 8s`).
    LogicalTrack,
}

/// Duplicate cluster of tracks sharing identical hash or logical identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    /// Grouping key.
    pub group_key: String,
    /// Detection criterion.
    pub kind: DuplicateKind,
    /// Member track IDs and basic metadata.
    pub track_ids: Vec<String>,
}

/// Half-open `[start, end)` range inside a sorted library view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRange {
    /// Inclusive start row index.
    pub start: usize,
    /// Exclusive end row index.
    pub end: usize,
}

/// Snapshot fence pinning a selection lease to an exact `(rowid_seq, version, file_key)` check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionFenceEntry {
    /// Selected row index.
    pub index: usize,
    /// Track `rowid_seq`.
    pub rowid_seq: i64,
    /// Track CAS version when selected.
    pub row_version: i64,
    /// Linked physical file key.
    pub file_key: String,
}

/// Active multi-range selection lease state.
#[derive(Debug, Clone)]
pub struct SelectionLease {
    /// Unique lease identifier.
    pub lease_id: String,
    /// Owning view/session identifier.
    pub owner: String,
    /// Sorted disjoint half-open `[start, end)` intervals.
    pub ranges: Vec<SelectionRange>,
    /// Library revision when the lease was created or last modified.
    pub library_revision: i64,
    /// Expiration timestamp in epoch ms (`120_000 ms` TTL).
    pub expires_at_ms: u64,
}

/// Manages bounded selection leases (`MAX_SESSIONS = 4`, `120s` TTL, `<= 4096` sorted disjoint ranges).
#[derive(Debug, Default)]
pub struct SelectionLeaseManager {
    leases: Mutex<Vec<SelectionLease>>,
}

impl SelectionLeaseManager {
    /// Creates an empty [`SelectionLeaseManager`].
    pub fn new() -> Self {
        Self::default()
    }

    fn gc_expired(leases: &mut Vec<SelectionLease>, now_ms: u64) {
        leases.retain(|lease| lease.expires_at_ms > now_ms);
    }

    /// Acquires or refreshes a selection lease for `owner` (evicting expired leases and enforcing
    /// `SELECTION_MAX_SESSIONS = 4` by LRU expiry if needed).
    pub fn acquire_or_refresh(
        &self,
        owner: &str,
        library_revision: i64,
        now_ms: u64,
    ) -> DbResult<SelectionLease> {
        let mut guard = self.leases.lock();
        Self::gc_expired(&mut guard, now_ms);
        if let Some(existing) = guard.iter_mut().find(|l| l.owner == owner) {
            existing.expires_at_ms = now_ms + SELECTION_LEASE_TTL_MS;
            existing.library_revision = library_revision;
            return Ok(existing.clone());
        }
        if guard.len() >= SELECTION_MAX_SESSIONS {
            guard.sort_by_key(|l| l.expires_at_ms);
            guard.remove(0);
        }
        let lease = SelectionLease {
            lease_id: Uuid::new_v4().to_string(),
            owner: owner.to_string(),
            ranges: Vec::new(),
            library_revision,
            expires_at_ms: now_ms + SELECTION_LEASE_TTL_MS,
        };
        guard.push(lease.clone());
        Ok(lease)
    }

    /// Replaces ranges in `lease_id`, normalizing overlapping/adjacent intervals and enforcing
    /// `SELECTION_MAX_RANGES = 4096`.
    pub fn replace_ranges(
        &self,
        lease_id: &str,
        mut raw_ranges: Vec<SelectionRange>,
        library_revision: i64,
        now_ms: u64,
    ) -> DbResult<SelectionLease> {
        let mut guard = self.leases.lock();
        Self::gc_expired(&mut guard, now_ms);
        let Some(lease) = guard.iter_mut().find(|l| l.lease_id == lease_id) else {
            return Err(DbError::NotFound(format!("selection lease {lease_id}")));
        };
        raw_ranges.retain(|r| r.start < r.end);
        let merged = merge_disjoint_ranges(raw_ranges);
        if merged.len() > SELECTION_MAX_RANGES {
            return Err(DbError::Capacity(format!(
                "selection ranges {} exceed max {}",
                merged.len(),
                SELECTION_MAX_RANGES
            )));
        }
        lease.ranges = merged;
        lease.library_revision = library_revision;
        lease.expires_at_ms = now_ms + SELECTION_LEASE_TTL_MS;
        Ok(lease.clone())
    }

    /// Toggles a half-open range `[start, end)` inside `lease_id` and re-normalizes intervals.
    pub fn toggle_range(
        &self,
        lease_id: &str,
        range: SelectionRange,
        library_revision: i64,
        now_ms: u64,
    ) -> DbResult<SelectionLease> {
        if range.start >= range.end {
            return Err(DbError::invalid_arg("empty selection range"));
        }
        let mut guard = self.leases.lock();
        Self::gc_expired(&mut guard, now_ms);
        let Some(lease) = guard.iter_mut().find(|l| l.lease_id == lease_id) else {
            return Err(DbError::NotFound(format!("selection lease {lease_id}")));
        };
        let next = toggle_interval_in_sorted(&lease.ranges, range);
        if next.len() > SELECTION_MAX_RANGES {
            return Err(DbError::Capacity(format!(
                "selection ranges {} exceed max {}",
                next.len(),
                SELECTION_MAX_RANGES
            )));
        }
        lease.ranges = next;
        lease.library_revision = library_revision;
        lease.expires_at_ms = now_ms + SELECTION_LEASE_TTL_MS;
        Ok(lease.clone())
    }

    /// Releases a selection lease immediately.
    pub fn release(&self, lease_id: &str) {
        let mut guard = self.leases.lock();
        guard.retain(|l| l.lease_id != lease_id);
    }

    /// Hydrates `(rowid_seq, row_version, file_key)` fence entries for all selected positions
    /// inside `snapshot`, bounded in SQLite `IN (...)` chunks (`<= 500` items per query).
    pub fn resolve_fenced_entries(
        &self,
        db: &TwilightDb,
        lease_id: &str,
        snapshot: &QueryWindowSnapshot,
        now_ms: u64,
    ) -> DbResult<Vec<SelectionFenceEntry>> {
        let lease = {
            let mut guard = self.leases.lock();
            Self::gc_expired(&mut guard, now_ms);
            guard
                .iter()
                .find(|l| l.lease_id == lease_id)
                .cloned()
                .ok_or_else(|| DbError::NotFound(format!("selection lease {lease_id}")))?
        };
        if lease.library_revision != snapshot.library_revision {
            return Err(DbError::StaleRevision {
                expected: lease.library_revision,
                actual: snapshot.library_revision,
            });
        }
        let mut indices = Vec::new();
        for r in &lease.ranges {
            let start = r.start.min(snapshot.rowids.len());
            let end = r.end.min(snapshot.rowids.len());
            for idx in start..end {
                indices.push((idx, snapshot.rowids[idx]));
            }
        }
        if indices.is_empty() {
            return Ok(Vec::new());
        }

        db.read(|conn| {
            let mut meta_by_rowid: HashMap<i64, (i64, String)> =
                HashMap::with_capacity(indices.len());
            for chunk in indices.chunks(500) {
                let placeholders = vec!["?"; chunk.len()].join(",");
                let sql = format!(
                    "SELECT rowid_seq, version, file_key FROM tracks WHERE rowid_seq IN ({placeholders})"
                );
                let mut stmt = conn.prepare(&sql)?;
                let params: Vec<Value> = chunk.iter().map(|(_, rid)| Value::from(*rid)).collect();
                let rows = stmt.query_map(params_from_iter(params), |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?))
                })?;
                for row in rows {
                    let (rid, ver, fkey) = row?;
                    meta_by_rowid.insert(rid, (ver, fkey));
                }
            }
            let mut entries = Vec::with_capacity(indices.len());
            for (index, rowid_seq) in indices {
                let Some((row_version, file_key)) = meta_by_rowid.get(&rowid_seq) else {
                    return Err(DbError::NotFound(format!(
                        "selection fence rowid_seq {rowid_seq} vanished"
                    )));
                };
                entries.push(SelectionFenceEntry {
                    index,
                    rowid_seq,
                    row_version: *row_version,
                    file_key: file_key.clone(),
                });
            }
            Ok(entries)
        })
    }
}

fn merge_disjoint_ranges(mut ranges: Vec<SelectionRange>) -> Vec<SelectionRange> {
    if ranges.is_empty() {
        return ranges;
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out = Vec::with_capacity(ranges.len());
    let mut cur = ranges[0];
    for r in ranges.into_iter().skip(1) {
        if r.start <= cur.end {
            cur.end = cur.end.max(r.end);
        } else {
            out.push(cur);
            cur = r;
        }
    }
    out.push(cur);
    out
}

/// Only the database inputs that determined a displayed order. A plain library query
/// does not depend on preferred versions or on listening history.
#[derive(Clone,Debug)]
pub struct QueryFence {
    pub library_revision:i64,
    pub versions:Option<crate::music_search::VersionStamp>,
    pub history_revision:Option<i64>,
}
impl QueryFence {
    pub fn library(revision:i64)->Self { Self{library_revision:revision,versions:None,history_revision:None} }
    pub fn check(&self,conn:&Connection)->DbResult<()> {
        for (scope,expected) in [("library",Some(self.library_revision)),("albumHistory",self.history_revision)] {
            if let Some(expected)=expected {let actual=get_browse_revision_conn(conn,scope)?; if expected!=actual {return Err(DbError::StaleRevision{expected,actual})}}
        }
        if let Some(expected)=&self.versions && crate::music_search::read_versions(conn)?.0!=*expected {
            return Err(DbError::invalid_arg("版本偏好已变化，请刷新后重试"));
        }
        Ok(())
    }
}

/// Resolve operation targets from the exact view order in one SQLite read snapshot.
/// A stale view is rejected instead of applying its row numbers to a changed library.
pub fn capture_selection_tracks(
    db: &TwilightDb,
    snapshot: &QueryWindowSnapshot,
    ranges: Vec<SelectionRange>,
) -> DbResult<Vec<TrackRecord>> {
    capture_selection_tracks_fenced(db,snapshot,ranges,&QueryFence::library(snapshot.library_revision))
}

pub fn capture_selection_tracks_fenced(db:&TwilightDb,snapshot:&QueryWindowSnapshot,ranges:Vec<SelectionRange>,fence:&QueryFence)->DbResult<Vec<TrackRecord>> {
    let ranges = merge_disjoint_ranges(ranges);
    if ranges.len() > SELECTION_MAX_RANGES
        || ranges
            .iter()
            .any(|r| r.start >= r.end || r.end > snapshot.total)
    {
        return Err(DbError::invalid_arg(
            "selection ranges are outside the library view",
        ));
    }
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        fence.check(&tx)?;
        let mut tracks = Vec::new();
        for range in ranges {
            for rowids in snapshot.rowids[range.start..range.end].chunks(LIBRARY_PAGE_SIZE) {
                let page = hydrate_rowids_in_order(&tx, rowids)?;
                if page.len() != rowids.len() {
                    return Err(DbError::NotFound(
                        "selected library track disappeared".into(),
                    ));
                }
                tracks.extend(page);
            }
        }
        tx.commit()?;
        Ok(tracks)
    })
}

pub(crate) fn validate_track_fences(conn: &Connection, tracks: &[TrackRecord]) -> DbResult<()> {
    let mut stmt =
        conn.prepare_cached("SELECT rowid_seq,version,file_key FROM tracks WHERE id=?1")?;
    for track in tracks {
        let current: Option<(i64, i64, String)> = stmt
            .query_row([&track.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((rowid, version, file_key)) = current else {
            return Err(DbError::NotFound(track.id.clone()));
        };
        if version != track.version {
            return Err(DbError::StaleRevision {
                expected: track.version,
                actual: version,
            });
        }
        if rowid != track.rowid_seq || file_key != track.file_key {
            return Err(DbError::invalid_arg("selected track identity changed"));
        }
    }
    Ok(())
}

fn toggle_interval_in_sorted(
    existing: &[SelectionRange],
    toggle: SelectionRange,
) -> Vec<SelectionRange> {
    let mut pts = Vec::with_capacity(existing.len() * 2 + 2);
    for r in existing {
        pts.push(r.start);
        pts.push(r.end);
    }
    pts.push(toggle.start);
    pts.push(toggle.end);
    pts.sort_unstable();
    pts.dedup();

    let mut out = Vec::new();
    for win in pts.windows(2) {
        let a = win[0];
        let b = win[1];
        if a >= b {
            continue;
        }
        let in_existing = existing.iter().any(|r| r.start <= a && b <= r.end);
        let in_toggle = toggle.start <= a && b <= toggle.end;
        if in_existing ^ in_toggle {
            out.push(SelectionRange { start: a, end: b });
        }
    }
    merge_disjoint_ranges(out)
}

/// 200-row LRU page cache + virtualized row-ID window reader for 100k+ track lists.
pub struct LibraryPagedReader {
    capacity_pages: usize,
    snapshot_rows: Option<Arc<[i64]>>,
    order: VecDeque<(i64, usize)>,
    pages: HashMap<(i64, usize), Arc<[TrackRecord]>>,
}

impl Default for LibraryPagedReader {
    fn default() -> Self {
        Self::new(32)
    }
}

impl LibraryPagedReader {
    /// Creates a new LRU page reader retaining up to `capacity_pages` (`* 200` tracks) warm.
    pub fn new(capacity_pages: usize) -> Self {
        Self {
            capacity_pages: capacity_pages.max(4),
            snapshot_rows: None,
            order: VecDeque::new(),
            pages: HashMap::new(),
        }
    }

    /// Clears all cached pages.
    pub fn invalidate(&mut self) {
        self.order.clear();
        self.pages.clear();
        self.snapshot_rows = None;
    }

    /// Reads an arbitrary `[offset, offset + limit)` window (`limit <= 1000`) directly via
    /// `WHERE rowid_seq IN (...)`, preserving exact [`QueryWindowSnapshot`] order.
    pub fn hydrate_window(
        &self,
        db: &TwilightDb,
        snapshot: &QueryWindowSnapshot,
        offset: usize,
        limit: usize,
    ) -> DbResult<LibraryPage> {
        let capped = limit.clamp(1, LIBRARY_MAX_PAGE_SIZE);
        let start = offset.min(snapshot.rowids.len());
        let end = (start + capped).min(snapshot.rowids.len());
        let slice = &snapshot.rowids[start..end];
        let items = db.read(|conn| hydrate_rowids_in_order(conn, slice))?;
        Ok(LibraryPage {
            offset: start,
            total: snapshot.total,
            items,
            library_revision: snapshot.library_revision,
        })
    }

    /// Fetches a 200-row page (`page_index * 200`), serving from the in-memory LRU cache on hit.
    pub fn hydrate_page_cached(
        &mut self,
        db: &TwilightDb,
        snapshot: &QueryWindowSnapshot,
        page_index: usize,
    ) -> DbResult<Arc<[TrackRecord]>> {
        // A database revision identifies the data, not the query or sort order. Keep the
        // snapshot allocation alive and invalidate when a different view is requested.
        if !self
            .snapshot_rows
            .as_ref()
            .is_some_and(|rows| Arc::ptr_eq(rows, &snapshot.rowids))
        {
            self.invalidate();
            self.snapshot_rows = Some(snapshot.rowids.clone());
        }
        let key = (snapshot.library_revision, page_index);
        if let Some(hit) = self.pages.get(&key).cloned() {
            self.order.retain(|k| *k != key);
            self.order.push_back(key);
            return Ok(hit);
        }

        let offset = page_index.saturating_mul(LIBRARY_PAGE_SIZE);
        let page = self.hydrate_window(db, snapshot, offset, LIBRARY_PAGE_SIZE)?;
        let arc: Arc<[TrackRecord]> = Arc::from(page.items);

        if self.pages.len() >= self.capacity_pages
            && let Some(evicted) = self.order.pop_front()
        {
            self.pages.remove(&evicted);
        }
        self.order.push_back(key);
        self.pages.insert(key, arc.clone());
        Ok(arc)
    }
}

/// Upserts a library root directory.
pub fn upsert_library_root(
    db: &TwilightDb,
    id: &str,
    path: &str,
    label: &str,
    enabled: bool,
    scan_mode: &str,
    last_scanned_at: Option<i64>,
) -> DbResult<()> {
    let now = now_epoch_ms();
    let norm = normalize_portable_library_path(path);
    db.write(|tx| {
        tx.execute(
            "INSERT INTO library_roots(id, path, label, enabled, scan_mode, last_scanned_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(id) DO UPDATE SET
                path = excluded.path,
                label = excluded.label,
                enabled = excluded.enabled,
                scan_mode = excluded.scan_mode,
                last_scanned_at = COALESCE(excluded.last_scanned_at, library_roots.last_scanned_at),
                updated_at = excluded.updated_at",
            params![id, norm, label, i64::from(enabled), scan_mode, last_scanned_at, now],
        )?;
        Ok(())
    })
}

/// Adds a path to `library_exclusions`.
pub fn add_library_exclusion(db: &TwilightDb, path: &str, reason: &str) -> DbResult<()> {
    let now = now_epoch_ms();
    let norm = normalize_portable_library_path(path);
    db.write(|tx| {
        tx.execute(
            "INSERT INTO library_exclusions(path, reason, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET reason = excluded.reason",
            params![norm, reason, now],
        )?;
        Ok(())
    })
}

/// Upserts a batch of physical files inside one `BEGIN IMMEDIATE` transaction.
pub fn upsert_physical_files(db: &TwilightDb, files: &[PhysicalFileInput]) -> DbResult<()> {
    if files.is_empty() {
        return Ok(());
    }
    let now = now_epoch_ms();
    db.write(|tx| upsert_physical_files_tx(tx, files, now))
}

pub(crate) fn upsert_physical_files_tx(
    tx: &Transaction<'_>,
    files: &[PhysicalFileInput],
    now_ms: i64,
) -> DbResult<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO physical_files(
            file_key, root_id, abs_path, portable_path, portable_path_rev, dir_path, file_name,
            ext, size, mtime_ms, content_hash, replaygain_track_db, replaygain_album_db,
            lufs_integrated, true_peak_db, dynamic_range, missing_since, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
        ON CONFLICT(file_key) DO UPDATE SET
            root_id = excluded.root_id,
            abs_path = excluded.abs_path,
            portable_path = excluded.portable_path,
            portable_path_rev = excluded.portable_path_rev,
            dir_path = excluded.dir_path,
            file_name = excluded.file_name,
            ext = excluded.ext,
            size = excluded.size,
            mtime_ms = excluded.mtime_ms,
            content_hash = COALESCE(excluded.content_hash, physical_files.content_hash),
            replaygain_track_db = COALESCE(excluded.replaygain_track_db, physical_files.replaygain_track_db),
            replaygain_album_db = COALESCE(excluded.replaygain_album_db, physical_files.replaygain_album_db),
            lufs_integrated = COALESCE(excluded.lufs_integrated, physical_files.lufs_integrated),
            true_peak_db = COALESCE(excluded.true_peak_db, physical_files.true_peak_db),
            dynamic_range = COALESCE(excluded.dynamic_range, physical_files.dynamic_range),
            missing_since = excluded.missing_since,
            updated_at = excluded.updated_at",
    )?;

    for f in files {
        let portable = normalize_portable_library_path(&f.abs_path);
        let portable_rev = reverse_playlist_path(&portable);
        let (dir_path, file_name, ext) = split_path_components(&portable);
        let file_key = if f.file_key.trim().is_empty() {
            compute_stable_hex_id("file:", &portable)
        } else {
            f.file_key.clone()
        };
        stmt.execute(params![
            file_key,
            f.root_id,
            f.abs_path,
            portable,
            portable_rev,
            dir_path,
            file_name,
            ext,
            f.size,
            f.mtime_ms,
            f.content_hash,
            f.replaygain_track_db,
            f.replaygain_album_db,
            f.lufs_integrated,
            f.true_peak_db,
            f.dynamic_range,
            f.missing_since,
            now_ms,
        ])?;
    }
    Ok(())
}

/// Upserts a batch of CUE sheet descriptors.
pub fn upsert_cue_sheets(db: &TwilightDb, cues: &[CueSheetInput]) -> DbResult<()> {
    if cues.is_empty() {
        return Ok(());
    }
    let now = now_epoch_ms();
    db.write(|tx| upsert_cue_sheets_tx(tx, cues, now))
}

pub(crate) fn upsert_cue_sheets_tx(
    tx: &Transaction<'_>,
    cues: &[CueSheetInput],
    now_ms: i64,
) -> DbResult<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO cue_sheets(
            cue_key, audio_file_key, cue_path, cue_mtime_ms, cue_hash, encoding, raw_meta_json, track_count, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
        ON CONFLICT(cue_key) DO UPDATE SET
            audio_file_key = excluded.audio_file_key,
            cue_path = excluded.cue_path,
            cue_mtime_ms = excluded.cue_mtime_ms,
            cue_hash = excluded.cue_hash,
            encoding = excluded.encoding,
            raw_meta_json = excluded.raw_meta_json,
            track_count = excluded.track_count,
            updated_at = excluded.updated_at",
    )?;
    for c in cues {
        let norm_cue = normalize_portable_library_path(&c.cue_path);
        stmt.execute(params![
            c.cue_key,
            c.audio_file_key,
            norm_cue,
            c.cue_mtime_ms,
            c.cue_hash,
            c.encoding,
            c.raw_meta_json,
            c.track_count,
            now_ms,
        ])?;
    }
    Ok(())
}

/// Inserts or updates a batch of tracks and rebuilds affected `albums`, `artists`,
/// `track_artist_credits`, and `browse_revisions`.
pub fn upsert_tracks(db: &TwilightDb, tracks: &[TrackInput]) -> DbResult<i64> {
    if tracks.is_empty() {
        return get_browse_revision(db, "library");
    }
    let now = now_epoch_ms();
    db.write(|tx| upsert_tracks_tx(tx, tracks, now, true))
}

/// Commits a scanner pass atomically: a new file fingerprint must never become visible
/// before its tracks. Personal preferences are read under the same write transaction.
pub fn commit_scanned_library(
    db: &TwilightDb,
    files: &[PhysicalFileInput],
    cues: &[CueSheetInput],
    tracks: &[TrackInput],
) -> DbResult<()> {
    commit_scanned_library_replacing(db, files, cues, tracks, &[]).map(|_| ())
}

/// A fingerprint cannot commit without both its new tracks and the removal of obsolete siblings.
pub fn commit_scanned_library_replacing(
    db: &TwilightDb,
    files: &[PhysicalFileInput],
    cues: &[CueSheetInput],
    tracks: &[TrackInput],
    stale_ids: &[String],
) -> DbResult<(i64, usize)> {
    let now = now_epoch_ms();
    db.write(|tx| {
        let mut tracks = tracks.to_vec();
        let mut files=files.to_vec();
        let mut cues=cues.to_vec();
        crate::local_catalog::adopt_scanned_ids(tx,&mut files,&mut cues,&mut tracks)?;
        {
            let mut personal =
                tx.prepare_cached("SELECT is_favorite, rating_steps FROM tracks WHERE id = ?1")?;
            for track in &mut tracks {
                if let Some((favorite, rating)) = personal
                    .query_row([&track.id], |row| {
                        Ok((row.get::<_, bool>(0)?, row.get::<_, Option<i64>>(1)?))
                    })
                    .optional()?
                {
                    track.is_favorite = favorite;
                    track.rating_steps = rating;
                }
            }
        }
        upsert_physical_files_tx(tx, &files, now)?;
        upsert_cue_sheets_tx(tx, &cues, now)?;
        if !tracks.is_empty() {
            upsert_tracks_tx(tx, &tracks, now, true)?;
            crate::local_catalog::index_committed(tx,tracks.iter().map(|t|&t.id),now)?;
        }
        let kept:HashSet<&str>=tracks.iter().map(|t|t.id.as_str()).collect();
        let mut stale=Vec::new();
        let mut seen=HashSet::new();
        for id in stale_ids {
            if !kept.contains(id.as_str()) && seen.insert(id) && tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND source='local')",[id],|r|r.get::<_,bool>(0))?{stale.push(id.clone());}
        }
        let removed=if stale.is_empty(){0}else{remove_tracks_tx(tx,&stale,now)?};
        if removed>0{
            tx.execute("INSERT INTO library_history(revision,kind,payload_json,created_at) SELECT COALESCE(MAX(revision),0)+1,'removal',?1,?2 FROM library_history",
                 params![serde_json::json!({"removedTrackIds":stale}).to_string(),now])?;
        }
        Ok((get_browse_revision_conn(tx,"library")?,removed))
    })
}

/// Artist keys are the local directory's stable address, not a provider's numeric identifier.
fn indexed_artist_links(source: &str, display: &str, raw: Option<&str>) -> DbResult<Vec<(String, String)>> {
    let payload = if source == "local" {
        raw.map(serde_json::from_str).transpose()?
    } else {
        // The provider's sidecar is optional evidence; its display label was always indexable.
        raw.and_then(|s| serde_json::from_str(s).ok())
    };
    let names = crate::identity::resolved_artist_credits(
        source, payload.as_ref().unwrap_or(&serde_json::Value::Null), display,
    ).into_iter().filter_map(|v| v["name"].as_str().map(str::to_owned));
    let mut unique = HashSet::new();
    Ok(names.filter_map(|name| {
        let norm = normalize_search_text(&name);
        let key = format!("artist:{}", if norm.is_empty() { name.to_lowercase() } else { norm });
        unique.insert(key.clone()).then_some((key, name))
    }).collect())
}

/// Internal high-throughput batch upsert used by both `upsert_tracks` and `legacy_sync`.
pub(crate) fn upsert_tracks_tx(
    tx: &Transaction<'_>,
    tracks: &[TrackInput],
    now_ms: i64,
    rebuild_collections: bool,
) -> DbResult<i64> {
    let mut track_stmt = tx.prepare_cached(
        "INSERT INTO tracks(
            id, file_key, version, source, source_track_id, logical_track_key, recording_key,
            recording_version_hint, album_key, title, artist, album, album_artist, genre, composer,
            year, release_date, track_number, disc_number, duration, sample_rate, bits_per_sample,
            channels, bitrate, codec, is_lossless, is_hi_res, cue_sheet_key, cue_track_no,
            cue_start_sec, cue_end_sec, sacd_iso_track, portable_path, portable_path_rev, dir_path,
            file_name, cover_ref, cover_source, lyrics_path, sort_title_blob, sort_artist_blob,
            sort_album_blob, pinyin_title, pinyin_artist, pinyin_album, search_norm_text,
            index_letter, added_at, updated_at, play_count, last_played_at, is_favorite, rating_steps
        ) VALUES (
            ?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28,
            ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41,
            ?42, ?43, ?44, ?45, ?46, ?47, ?48, ?49, ?50, ?51, ?52
        )
        ON CONFLICT(id) DO UPDATE SET
            file_key = excluded.file_key,
            version = tracks.version + 1,
            source = excluded.source,
            source_track_id = excluded.source_track_id,
            logical_track_key = excluded.logical_track_key,
            recording_key = excluded.recording_key,
            recording_version_hint = excluded.recording_version_hint,
            album_key = excluded.album_key,
            title = excluded.title,
            artist = excluded.artist,
            album = excluded.album,
            album_artist = excluded.album_artist,
            genre = excluded.genre,
            composer = excluded.composer,
            year = excluded.year,
            release_date = excluded.release_date,
            track_number = excluded.track_number,
            disc_number = excluded.disc_number,
            duration = excluded.duration,
            sample_rate = excluded.sample_rate,
            bits_per_sample = excluded.bits_per_sample,
            channels = excluded.channels,
            bitrate = excluded.bitrate,
            codec = excluded.codec,
            is_lossless = excluded.is_lossless,
            is_hi_res = excluded.is_hi_res,
            cue_sheet_key = excluded.cue_sheet_key,
            cue_track_no = excluded.cue_track_no,
            cue_start_sec = excluded.cue_start_sec,
            cue_end_sec = excluded.cue_end_sec,
            sacd_iso_track = excluded.sacd_iso_track,
            portable_path = excluded.portable_path,
            portable_path_rev = excluded.portable_path_rev,
            dir_path = excluded.dir_path,
            file_name = excluded.file_name,
            cover_ref = COALESCE(excluded.cover_ref, tracks.cover_ref),
            cover_source = COALESCE(excluded.cover_source, tracks.cover_source),
            lyrics_path = COALESCE(excluded.lyrics_path, tracks.lyrics_path),
            sort_title_blob = excluded.sort_title_blob,
            sort_artist_blob = excluded.sort_artist_blob,
            sort_album_blob = excluded.sort_album_blob,
            pinyin_title = excluded.pinyin_title,
            pinyin_artist = excluded.pinyin_artist,
            pinyin_album = excluded.pinyin_album,
            search_norm_text = excluded.search_norm_text,
            index_letter = excluded.index_letter,
            updated_at = excluded.updated_at,
            play_count = MAX(tracks.play_count, excluded.play_count),
            last_played_at = MAX(tracks.last_played_at, excluded.last_played_at),
            is_favorite = excluded.is_favorite,
            rating_steps = COALESCE(excluded.rating_steps, tracks.rating_steps)",
    )?;

    let mut ext_stmt = tx.prepare_cached(
        "INSERT INTO track_ext(track_id, replaygain_json, cue_meta_json, external_urls_json, extra_tags_json, source_payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(track_id) DO UPDATE SET
            replaygain_json = COALESCE(excluded.replaygain_json, track_ext.replaygain_json),
            cue_meta_json = COALESCE(excluded.cue_meta_json, track_ext.cue_meta_json),
            external_urls_json = COALESCE(excluded.external_urls_json, track_ext.external_urls_json),
            extra_tags_json = COALESCE(excluded.extra_tags_json, track_ext.extra_tags_json),
            source_payload_json = CASE WHEN ?7 THEN json_set(COALESCE(track_ext.source_payload_json,'{}'),'$.filePath',?8) ELSE COALESCE(excluded.source_payload_json, track_ext.source_payload_json) END",
    )?;

    let mut prior_album = tx.prepare_cached("SELECT album_key FROM tracks WHERE id=?1 AND album_key<>?2")?;
    let mut stored_payload = tx.prepare_cached("SELECT source_payload_json FROM track_ext WHERE track_id=?1")?;
    let mut del_credit_stmt =
        tx.prepare_cached("DELETE FROM track_artist_credits WHERE track_id = ?1 RETURNING artist_key")?;
    let mut ins_credit_stmt = tx.prepare_cached(
        "INSERT INTO track_artist_credits(track_id, ord, artist_key, artist_name, role)
         VALUES (?1, ?2, ?3, ?4, 'primary')",
    )?;

    let mut touched_albums: HashSet<String> = HashSet::new();
    let mut touched_artists: HashSet<String> = HashSet::new();

    for t in tracks {
        let source = if t.source.trim().is_empty() {
            "local"
        } else {
            t.source.trim()
        };
        let portable = normalize_portable_library_path(&t.file_path);
        let portable_rev = reverse_playlist_path(&portable);
        let (dir_path, file_name, _) = split_path_components(&portable);
        let logical_key = get_logical_track_key(&t.id, &t.title, &t.artist);
        let ver_hint = recording_version_hint(Some(&t.title), Some(&t.album));
        let recording_key = get_recording_identity_key(&t.id, &t.title, &t.artist, Some(&t.album));
        let album_key = get_album_identity(
            &t.album,
            &t.artist,
            t.album_id.as_deref(),
            // Existing external records use their directory as fallback when artist and
            // album artist coincide. Never silently re-key a provider-owned source.
            Some(t.album_artist.trim()).filter(|owner| !owner.is_empty() && (
                source == "local" || dir_path.is_empty() || !owner.eq_ignore_ascii_case(t.artist.trim())
            )),
            Some(dir_path.as_str()).filter(|s| !s.is_empty()),
        );
        let sort_title = build_zh_sort_key(&t.title);
        let sort_artist = build_zh_sort_key(&t.artist);
        let sort_album = build_zh_sort_key(&t.album);
        let pinyin_title = get_pinyin_initials(&t.title);
        let pinyin_artist = get_pinyin_initials(&t.artist);
        let pinyin_album = get_pinyin_initials(&t.album);
        let search_norm = normalize_search_text(&format!(
            "{} {} {} {} {} {} {} {}",
            t.title,
            t.artist,
            t.album,
            pinyin_title,
            pinyin_artist,
            pinyin_album,
            file_name,
            t.genre
        ));
        let letter_base = if t.title.trim().is_empty() {
            &file_name
        } else {
            &t.title
        };
        let index_letter = collection_index_letter(letter_base).to_string();
        let added_at = if t.added_at > 0 { t.added_at } else { now_ms };

        if rebuild_collections
            && let Some(old) = prior_album.query_row(params![t.id,album_key], |r| r.get::<_,String>(0)).optional()? {
            touched_albums.insert(old);
        }
        track_stmt.execute(params![
            t.id,
            t.file_key,
            source,
            t.source_track_id,
            logical_key,
            recording_key,
            ver_hint,
            album_key,
            t.title,
            t.artist,
            t.album,
            t.album_artist,
            t.genre,
            t.composer,
            t.year,
            t.release_date,
            t.track_number,
            t.disc_number,
            t.duration,
            t.sample_rate,
            t.bits_per_sample,
            t.channels,
            t.bitrate,
            t.codec,
            i64::from(t.is_lossless),
            i64::from(t.is_hi_res),
            t.cue_sheet_key,
            t.cue_track_no,
            t.cue_start_sec,
            t.cue_end_sec,
            t.sacd_iso_track,
            portable,
            portable_rev,
            dir_path,
            file_name,
            t.cover_ref,
            t.cover_source,
            t.lyrics_path,
            sort_title,
            sort_artist,
            sort_album,
            pinyin_title,
            pinyin_artist,
            pinyin_album,
            search_norm,
            index_letter,
            added_at,
            now_ms,
            t.play_count,
            t.last_played_at,
            i64::from(t.is_favorite),
            t.rating_steps,
        ])?;

        // Keep the original JS spelling for source identities (bookmarks). Search and
        // physical lookup continue to use portable_path. A path-only update must not
        // replace an existing provider payload.
        let path_only = t.source_payload_json.is_none() && t.source=="local" && t.file_path != portable;
        let path_payload = if path_only {Some(serde_json::json!({"filePath":t.file_path}).to_string())}
        else if t.source=="local" && t.file_path!=portable {
            t.source_payload_json.as_deref().and_then(|raw|serde_json::from_str::<serde_json::Value>(raw).ok())
                .filter(|v|v.is_object() && v["filePath"].as_str().is_none())
                .map(|mut v|{v["filePath"]=t.file_path.clone().into();v.to_string()})
        } else {None};
        if path_only || t.replaygain_json.is_some()
            || t.cue_meta_json.is_some()
            || t.external_urls_json.is_some()
            || t.extra_tags_json.is_some()
            || t.source_payload_json.is_some()
        {
            ext_stmt.execute(params![
                t.id,
                t.replaygain_json,
                t.cue_meta_json,
                t.external_urls_json,
                t.extra_tags_json,
                path_payload.as_deref().or(t.source_payload_json.as_deref()),
                path_only, t.file_path,
            ])?;
        }

        for old in del_credit_stmt.query_map([&t.id], |r| r.get::<_, String>(0))? {
            touched_artists.insert(old?);
        }
        let retained: Option<String> = if t.source_payload_json.is_none() {
            stored_payload.query_row([&t.id], |r| r.get(0)).optional()?.flatten()
        } else { None };
        let credits = indexed_artist_links(source, &t.artist, t.source_payload_json.as_deref().or(retained.as_deref()))?;
        for (ord, (akey, name)) in credits.into_iter().enumerate() {
            ins_credit_stmt.execute(params![t.id, ord as i64, akey, name])?;
            touched_artists.insert(akey);
        }
        touched_albums.insert(album_key);
    }

    drop(track_stmt);
    drop(ext_stmt);
    drop(del_credit_stmt);
    drop(ins_credit_stmt);

    if rebuild_collections {
        rebuild_album_summaries_tx(tx, &touched_albums, now_ms)?;
        rebuild_artist_summaries_tx(tx, &touched_artists, now_ms)?;
    }

    bump_browse_revision_tx(tx, "library", now_ms)
}

/// Upgrade the derived local browse indexes once. Only rows whose projections differ are rewritten.
pub(crate) fn upgrade_local_credit_index(conn: &rusqlite::Connection) -> DbResult<()> {
    const MARKER: &str = "native.localArtistIndex.v2";
    if conn.query_row("SELECT EXISTS(SELECT 1 FROM browse_revisions WHERE scope=?1)", [MARKER], |r|r.get::<_,bool>(0))? {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let now = now_epoch_ms();
    let mut albums = HashSet::new();
    let mut artists = HashSet::new();
    let mut reproject = Vec::new();
    {
        let mut tracks = tx.prepare("SELECT t.id,t.artist,t.album,t.album_artist,t.dir_path,t.album_key,e.source_payload_json
            FROM tracks t LEFT JOIN track_ext e ON e.track_id=t.id WHERE t.source='local' ORDER BY t.rowid_seq")?;
        let mut rows = tracks.query([])?;
        let mut credits = tx.prepare("SELECT artist_key,artist_name FROM track_artist_credits WHERE track_id=?1 AND role='primary' ORDER BY ord")?;
        let mut active = tx.prepare("SELECT EXISTS(SELECT 1 FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id
            WHERE s.provider='local' AND s.track_id=?1 AND s.availability='indexed' AND m.owner='local')")?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let artist: String = row.get(1)?;
            let album: String = row.get(2)?;
            let owner: String = row.get(3)?;
            let dir: String = row.get(4)?;
            let old_album: String = row.get(5)?;
            let raw: Option<String> = row.get(6)?;
            let key = get_album_identity(&album, &artist, old_album.strip_prefix("id:"), Some(&owner), Some(&dir));
            let old = credits.query_map([&id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?
                .collect::<Result<Vec<_>,_>>()?;
            let new = indexed_artist_links("local", &artist, raw.as_deref())?;
            if old == new && old_album == key { continue; }
            albums.extend([old_album.clone(),key.clone()]);
            artists.extend(old.iter().chain(&new).map(|(k,_)|k.clone()));
            if old_album != key {
                tx.prepare_cached("UPDATE tracks SET album_key=?2 WHERE id=?1")?.execute(params![id,key])?;
            }
            if old != new {
                tx.prepare_cached("DELETE FROM track_artist_credits WHERE track_id=?1 AND role='primary'")?.execute([&id])?;
                let mut insert = tx.prepare_cached("INSERT INTO track_artist_credits(track_id,ord,artist_key,artist_name,role)
                    VALUES(?1,?2,?3,?4,'primary')")?;
                for (i,(k,n)) in new.iter().enumerate() { insert.execute(params![id,i as i64,k,n])?; }
            }
            if active.query_row([&id], |r|r.get::<_,bool>(0))? { reproject.push(id); }
        }
    }
    if !albums.is_empty() || !artists.is_empty() {
        rebuild_album_summaries_tx(&tx, &albums, now)?;
        rebuild_artist_summaries_tx(&tx, &artists, now)?;
        crate::local_catalog::index_committed(&tx, reproject.iter(), now)?;
        bump_browse_revision_tx(&tx, "library", now)?;
    }
    bump_browse_revision_tx(&tx, MARKER, now)?;
    tx.commit()?;
    Ok(())
}

/// Rebuilds `albums` and `artists` aggregation tables across the full `tracks` table.
pub fn rebuild_all_collections(db: &TwilightDb) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| rebuild_all_collections_tx(tx, now))
}

pub(crate) fn rebuild_all_collections_tx(tx: &Transaction<'_>, now_ms: i64) -> DbResult<()> {
    let album_keys: Vec<String> = {
        let mut stmt = tx.prepare("SELECT DISTINCT album_key FROM tracks WHERE album_key <> ''")?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let artist_keys: Vec<String> = {
        let mut stmt = tx.prepare("SELECT DISTINCT artist_key FROM track_artist_credits")?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    tx.execute("DELETE FROM albums", [])?;
    tx.execute("DELETE FROM artists", [])?;
    let album_set: HashSet<String> = album_keys.into_iter().collect();
    let artist_set: HashSet<String> = artist_keys.into_iter().collect();
    rebuild_album_summaries_tx(tx, &album_set, now_ms)?;
    rebuild_artist_summaries_tx(tx, &artist_set, now_ms)?;
    Ok(())
}

fn rebuild_album_summaries_tx(
    tx: &Transaction<'_>,
    album_keys: &HashSet<String>,
    now_ms: i64,
) -> DbResult<()> {
    if album_keys.is_empty() {
        return Ok(());
    }
    let mut agg_stmt = tx.prepare_cached(
        "SELECT
            COALESCE(NULLIF(MAX(album), ''), '未知专辑'),
            COALESCE(NULLIF(MAX(album_artist), ''), MAX(artist), '未知艺术家'),
            COALESCE(MAX(dir_path), ''),
            MAX(release_date),
            MAX(year),
            COUNT(*),
            COALESCE(SUM(duration), 0.0),
            MAX(cover_ref)
         FROM tracks WHERE album_key = ?1",
    )?;
    let mut upsert_stmt = tx.prepare_cached(
        "INSERT INTO albums(
            album_key, title, album_artist, dir_path, sort_title_blob, sort_artist_blob,
            pinyin_initials, index_letter, release_date, release_year, track_count,
            total_duration, cover_ref, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
        ON CONFLICT(album_key) DO UPDATE SET
            title = excluded.title,
            album_artist = excluded.album_artist,
            dir_path = excluded.dir_path,
            sort_title_blob = excluded.sort_title_blob,
            sort_artist_blob = excluded.sort_artist_blob,
            pinyin_initials = excluded.pinyin_initials,
            index_letter = excluded.index_letter,
            release_date = excluded.release_date,
            release_year = excluded.release_year,
            track_count = excluded.track_count,
            total_duration = excluded.total_duration,
            cover_ref = COALESCE(excluded.cover_ref, albums.cover_ref),
            updated_at = excluded.updated_at",
    )?;
    let mut del_stmt = tx.prepare_cached("DELETE FROM albums WHERE album_key = ?1")?;

    for key in album_keys {
        if key.is_empty() {
            continue;
        }
        let (title, album_artist, dir_path, rel_date, rel_year, count, total_dur, cover): (
            String,
            String,
            String,
            Option<String>,
            Option<i64>,
            i64,
            f64,
            Option<String>,
        ) = agg_stmt.query_row(params![key], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?;
        if count == 0 {
            del_stmt.execute(params![key])?;
            continue;
        }
        let sort_title = build_zh_sort_key(&title);
        let sort_artist = build_zh_sort_key(&album_artist);
        let pinyin = get_pinyin_initials(&title);
        let letter = collection_index_letter(&title).to_string();
        upsert_stmt.execute(params![
            key,
            title,
            album_artist,
            dir_path,
            sort_title,
            sort_artist,
            pinyin,
            letter,
            rel_date,
            rel_year,
            count,
            total_dur,
            cover,
            now_ms,
        ])?;
    }
    Ok(())
}

fn rebuild_artist_summaries_tx(
    tx: &Transaction<'_>,
    artist_keys: &HashSet<String>,
    now_ms: i64,
) -> DbResult<()> {
    if artist_keys.is_empty() {
        return Ok(());
    }
    let mut agg_stmt = tx.prepare_cached(
        "SELECT
            MAX(c.artist_name),
            COUNT(DISTINCT c.track_id),
            COUNT(DISTINCT t.album_key),
            MAX(t.cover_ref)
         FROM track_artist_credits c
         JOIN tracks t ON t.id = c.track_id
         WHERE c.artist_key = ?1",
    )?;
    let mut upsert_stmt = tx.prepare_cached(
        "INSERT INTO artists(
            artist_key, name, sort_name_blob, pinyin_initials, index_letter,
            track_count, album_count, cover_ref, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
        ON CONFLICT(artist_key) DO UPDATE SET
            name = excluded.name,
            sort_name_blob = excluded.sort_name_blob,
            pinyin_initials = excluded.pinyin_initials,
            index_letter = excluded.index_letter,
            track_count = excluded.track_count,
            album_count = excluded.album_count,
            cover_ref = COALESCE(excluded.cover_ref, artists.cover_ref),
            updated_at = excluded.updated_at",
    )?;
    let mut del_stmt = tx.prepare_cached("DELETE FROM artists WHERE artist_key = ?1")?;

    for key in artist_keys {
        if key.is_empty() {
            continue;
        }
        let row: (Option<String>, i64, i64, Option<String>) = agg_stmt
            .query_row(params![key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
        let Some(name) = row.0 else {
            del_stmt.execute(params![key])?;
            continue;
        };
        if row.1 == 0 {
            del_stmt.execute(params![key])?;
            continue;
        }
        let sort_name = build_zh_sort_key(&name);
        let pinyin = get_pinyin_initials(&name);
        let letter = collection_index_letter(&name).to_string();
        upsert_stmt.execute(params![
            key, name, sort_name, pinyin, letter, row.1, row.2, row.3, now_ms,
        ])?;
    }
    Ok(())
}

/// Applies an optimistic CAS metadata patch to a single track (`StaleRevision` on `version` mismatch).
pub fn patch_track(db: &TwilightDb, track_id: &str, patch: &TrackPatch) -> DbResult<TrackRecord> {
    let now = now_epoch_ms();
    db.write(|tx| patch_track_tx(tx, track_id, patch, None, now))
}

#[path = "track_metadata.rs"]
pub mod metadata_match;

fn patch_track_tx(
    tx: &Transaction<'_>,
    track_id: &str,
    patch: &TrackPatch,
    metadata: Option<&serde_json::Map<String, serde_json::Value>>,
    now: i64,
) -> DbResult<TrackRecord> {
        let mut current = get_track_by_id_conn(tx, track_id)?
            .ok_or_else(|| DbError::NotFound(format!("track {track_id}")))?;
        if let Some(expected) = patch.expected_version
            && current.version != expected
        {
            return Err(DbError::StaleRevision {
                expected,
                actual: current.version,
            });
        }
        if let Some(ref title) = patch.title {
            current.title = title.clone();
        }
        if let Some(ref artist) = patch.artist {
            current.artist = artist.clone();
        }
        if let Some(ref album) = patch.album {
            current.album = album.clone();
        }
        if let Some(ref album_artist) = patch.album_artist {
            current.album_artist = album_artist.clone();
        }
        if let Some(ref genre) = patch.genre {
            current.genre = genre.clone();
        }
        if let Some(ref composer) = patch.composer {
            current.composer = composer.clone();
        }
        if let Some(year) = patch.year {
            current.year = year;
        }
        if let Some(ref rel) = patch.release_date {
            current.release_date = rel.clone();
        }
        if let Some(tn) = patch.track_number {
            current.track_number = tn;
        }
        if let Some(dn) = patch.disc_number {
            current.disc_number = dn;
        }
        if let Some(ref cov) = patch.cover_ref {
            current.cover_ref = cov.clone();
        }
        if let Some(ref csrc) = patch.cover_source {
            current.cover_source = csrc.clone();
        }
        if let Some(ref lrc) = patch.lyrics_path {
            current.lyrics_path = lrc.clone();
        }
        if let Some(fav) = patch.is_favorite {
            current.is_favorite = fav;
        }
        if let Some(rating) = patch.rating_steps {
            current.rating_steps = rating;
        }

        let source_payload_json = if let Some(fields) = metadata {
            let mut current_payload = crate::music_search::track_data(tx, &current)?;
            if !fields.contains_key("filePath") {
                let original: Option<String> = tx.query_row("SELECT json_extract(source_payload_json,'$.filePath') FROM track_ext WHERE track_id=?1",[&current.id],|r|r.get(0)).optional()?.flatten();
                if let Some(raw)=original.filter(|v|normalize_portable_library_path(v)==current.portable_path){current_payload["filePath"]=raw.into();}
            }
            current_payload.as_object_mut().unwrap().extend(fields.clone());
            Some(current_payload.to_string())
        } else {
            None
        };
        let input = TrackInput {
            id: current.id.clone(),
            file_key: current.file_key.clone(),
            source: current.source.clone(),
            source_track_id: current.source_track_id.clone(),
            title: current.title.clone(),
            artist: current.artist.clone(),
            album: current.album.clone(),
            album_artist: current.album_artist.clone(),
            album_id: current.album_key.strip_prefix("id:").map(str::to_owned),
            genre: current.genre.clone(),
            composer: current.composer.clone(),
            year: current.year,
            release_date: current.release_date.clone(),
            track_number: current.track_number,
            disc_number: current.disc_number,
            duration: current.duration,
            sample_rate: current.sample_rate,
            bits_per_sample: current.bits_per_sample,
            channels: current.channels,
            bitrate: current.bitrate,
            codec: current.codec.clone(),
            is_lossless: current.is_lossless,
            is_hi_res: current.is_hi_res,
            cue_sheet_key: current.cue_sheet_key.clone(),
            cue_track_no: current.cue_track_no,
            cue_start_sec: current.cue_start_sec,
            cue_end_sec: current.cue_end_sec,
            sacd_iso_track: current.sacd_iso_track,
            file_path: current.portable_path.clone(),
            cover_ref: current.cover_ref.clone(),
            cover_source: current.cover_source.clone(),
            lyrics_path: current.lyrics_path.clone(),
            added_at: current.added_at,
            play_count: current.play_count,
            last_played_at: current.last_played_at,
            is_favorite: current.is_favorite,
            rating_steps: current.rating_steps,
            replaygain_json: None,
            cue_meta_json: None,
            external_urls_json: None,
            extra_tags_json: None,
            source_payload_json,
        };
        upsert_tracks_tx(tx, &[input], now, true)?;
        crate::local_catalog::index_committed(tx, std::iter::once(track_id), now)?;
        get_track_by_id_conn(tx, track_id)?
            .ok_or_else(|| DbError::NotFound(format!("track {track_id}")))
}

/// Removes tracks by IDs in a single transaction, pruning affected artists/albums and bumping
/// the `library` browse revision.
pub fn remove_tracks(db: &TwilightDb, track_ids: &[String]) -> DbResult<usize> {
    if track_ids.is_empty() {
        return Ok(0);
    }
    let now = now_epoch_ms();
    db.write(|tx| remove_tracks_tx(tx, track_ids, now))
}
fn remove_tracks_tx(tx: &Transaction<'_>, track_ids: &[String], now: i64) -> DbResult<usize> {
    let mut touched_albums = HashSet::new();
    let mut touched_artists = HashSet::new();
    let mut find_album = tx.prepare_cached("SELECT album_key FROM tracks WHERE id = ?1")?;
    let mut find_artists =
        tx.prepare_cached("SELECT artist_key FROM track_artist_credits WHERE track_id = ?1")?;
    let mut del_track = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
    let mut deleted = 0usize;

    for id in track_ids {
        if let Some(akey) = find_album
            .query_row(params![id], |r| r.get::<_, String>(0))
            .optional()?
            && !akey.is_empty()
        {
            touched_albums.insert(akey);
        }
        for row in find_artists.query_map(params![id], |r| r.get::<_, String>(0))? {
            touched_artists.insert(row?);
        }
        deleted += del_track.execute(params![id])?;
    }
    drop(find_album);
    drop(find_artists);
    drop(del_track);
    crate::local_catalog::retire(tx, track_ids, now)?;

    rebuild_album_summaries_tx(tx, &touched_albums, now)?;
    rebuild_artist_summaries_tx(tx, &touched_artists, now)?;
    bump_browse_revision_tx(tx, "library", now)?;
    Ok(deleted)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryResetResult {
    pub revision: i64,
    pub reset_epoch: i64,
    pub removed_tracks: usize,
    pub removed_files: usize,
}

/// Persistent invalidation fence for scan journals saved before a library reset.
pub fn library_reset_epoch(db: &TwilightDb) -> DbResult<i64> {
    db.read(library_reset_epoch_conn)
}

fn library_reset_epoch_conn(conn: &Connection) -> DbResult<i64> {
    Ok(conn
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'library_reset_epoch'",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

/// Clears the local media index atomically. Files on disk, configured roots,
/// exclusions, playlists, queue occurrences and personal/history records remain.
/// Callers must drain scanner work before invoking this mutation.
pub fn reset_local_library(
    db: &TwilightDb,
    expected_revision: i64,
) -> DbResult<LibraryResetResult> {
    db.write(|tx| {
        let actual = get_browse_revision_conn(tx, "library")?;
        if actual != expected_revision {
            return Err(DbError::StaleRevision { expected: expected_revision, actual });
        }
        let mut albums = tx.prepare("SELECT DISTINCT album_key FROM tracks WHERE source = 'local'")?;
        let touched_albums = albums.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        let mut artists = tx.prepare("SELECT DISTINCT c.artist_key FROM track_artist_credits c JOIN tracks t ON t.id = c.track_id WHERE t.source = 'local'")?;
        let touched_artists = artists.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        let removed_files: usize = tx.query_row(
            "SELECT count(DISTINCT lower(portable_path)) FROM tracks WHERE source = 'local' AND portable_path <> ''",
            [], |r| r.get(0),
        )?;
        crate::local_catalog::retire_all_local_tracks(tx,now_epoch_ms())?;
        let removed_tracks = tx.execute("DELETE FROM tracks WHERE source = 'local'", [])?;
        // Clearing fingerprints ensures explicit reimport parses unchanged files again.
        tx.execute("DELETE FROM cue_sheets WHERE audio_file_key IS NULL OR NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = cue_sheets.audio_file_key)", [])?;
        tx.execute("DELETE FROM physical_files WHERE NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = physical_files.file_key)", [])?;
        let now = now_epoch_ms();
        rebuild_album_summaries_tx(tx, &touched_albums, now)?;
        rebuild_artist_summaries_tx(tx, &touched_artists, now)?;
        let reset_epoch = library_reset_epoch_conn(tx)? + 1;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('library_reset_epoch', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [reset_epoch.to_string()],
        )?;
        let revision = bump_browse_revision_tx(tx, "library", now)?;
        Ok(LibraryResetResult { revision, reset_epoch, removed_tracks, removed_files })
    })
}

/// Fetches a single track by `id`.
pub fn get_track_by_id(db: &TwilightDb, id: &str) -> DbResult<Option<TrackRecord>> {
    db.read(|conn| get_track_by_id_conn(conn, id))
}

pub(crate) fn get_track_by_id_conn(conn: &Connection, id: &str) -> DbResult<Option<TrackRecord>> {
    let sql = format!("{TRACK_SELECT_COLS} FROM tracks t WHERE t.id = ?1");
    conn.query_row(&sql, params![id], row_to_track_record)
        .optional()
        .map_err(DbError::from)
}

/// Returns current browse revision for `scope` (`"library"`, `"metadata"`, `"playlists"`).
pub fn get_browse_revision(db: &TwilightDb, scope: &str) -> DbResult<i64> {
    db.read(|conn| get_browse_revision_conn(conn, scope))
}

pub(crate) fn get_browse_revision_conn(conn: &Connection, scope: &str) -> DbResult<i64> {
    let rev: Option<i64> = conn
        .query_row(
            "SELECT revision FROM browse_revisions WHERE scope = ?1",
            params![scope],
            |r| r.get(0),
        )
        .optional()?;
    Ok(rev.unwrap_or(1))
}

pub(crate) fn bump_browse_revision_tx(
    tx: &Transaction<'_>,
    scope: &str,
    now_ms: i64,
) -> DbResult<i64> {
    tx.execute(
        "INSERT INTO browse_revisions(scope, revision, updated_at) VALUES (?1, 1, ?2)
         ON CONFLICT(scope) DO UPDATE SET revision = browse_revisions.revision + 1, updated_at = excluded.updated_at",
        params![scope, now_ms],
    )?;
    let rev: i64 = tx.query_row(
        "SELECT revision FROM browse_revisions WHERE scope = ?1",
        params![scope],
        |r| r.get(0),
    )?;
    Ok(rev)
}

/// The web remote requests a literal title/artist/album substring in insertion order.
pub fn remote_literal_window(db:&TwilightDb,needle:&str,selected:Option<&str>)->DbResult<QueryWindowSnapshot>{
    if needle.trim().is_empty(){
        return query_window_snapshot(db,&LibraryQuery{sort:LibrarySort::RowOrder,anchor_id:selected.map(str::to_owned),..Default::default()});
    }
    let needle=needle.trim().to_lowercase();
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;let library_revision=get_browse_revision_conn(&tx,"library")?;
        let mut ids=Vec::new();let mut total_duration=0.;let mut anchor_index=None;
        {let mut stmt=tx.prepare_cached("SELECT rowid_seq,id,title,artist,album,duration FROM tracks ORDER BY rowid_seq")?;
        let mut rows=stmt.query([])?;while let Some(row)=rows.next()?{
           if ![row.get::<_,String>(2)?,row.get(3)?,row.get(4)?].iter().any(|s|s.to_lowercase().contains(&needle)){continue;}
           if selected.is_some_and(|id|row.get_ref(1).ok().and_then(|v|v.as_str().ok())==Some(id)){anchor_index=Some(ids.len());}
           ids.push(row.get(0)?);total_duration+=row.get::<_,f64>(5)?;
        }}
        tx.commit()?;Ok(QueryWindowSnapshot{total:ids.len(),rowids:ids.into(),total_duration,anchor_index,library_revision,letter_offsets:vec![]})
    })
}


/// Executes a [`LibraryQuery`] and builds a lightweight [`QueryWindowSnapshot`] using covering
/// B-tree index scans (`< 15 ms` for 100k+ unfiltered rows) or FTS5 + BM25 re-ranking when
/// `query.search` is active.

pub fn query_window_snapshot(
    db: &TwilightDb,
    query: &LibraryQuery,
) -> DbResult<QueryWindowSnapshot> {
    db.read(|conn| {
        let library_revision = get_browse_revision_conn(conn, "library")?;
        if let Some(search_raw) = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return query_search_snapshot_conn(conn, query, search_raw, library_revision);
        }

        let (sql, params) = build_indexed_snapshot_sql(query);
        let mut stmt = conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(params))?;

        let mut rowids = Vec::new();
        let mut total_duration = 0.0_f64;
        let mut bucket_first = [usize::MAX; 27];
        let mut bucket_counts = [0usize; 27];

        while let Some(row) = rows.next()? {
            let rowid_seq: i64 = row.get(0)?;
            let letter_byte = row
                .get_ref(1)?
                .as_str()
                .ok()
                .and_then(|s| s.as_bytes().first().copied())
                .map(|b| b.to_ascii_uppercase());
            let dur: f64 = row.get(2)?;
            let idx = rowids.len();
            rowids.push(rowid_seq);
            total_duration += dur;

            let bucket = match letter_byte {
                Some(b @ b'A'..=b'Z') => (b - b'A') as usize,
                _ => 26,
            };
            if bucket_first[bucket] == usize::MAX {
                bucket_first[bucket] = idx;
            }
            bucket_counts[bucket] += 1;
        }

        let anchor_index = resolve_anchor_index(conn, query.anchor_id.as_deref(), &rowids)?;
        let mut letter_offsets = Vec::with_capacity(27);
        for b in 0..26 {
            if bucket_counts[b] > 0 {
                letter_offsets.push(LetterOffset {
                    letter: (b'A' + b as u8) as char,
                    offset: bucket_first[b],
                    count: bucket_counts[b],
                });
            }
        }
        if bucket_counts[26] > 0 {
            letter_offsets.push(LetterOffset {
                letter: '#',
                offset: bucket_first[26],
                count: bucket_counts[26],
            });
        }
        let total = rowids.len();
        Ok(QueryWindowSnapshot {
            rowids: Arc::from(rowids),
            total,
            total_duration,
            anchor_index,
            letter_offsets,
            library_revision,
        })
    })
}

fn query_search_snapshot_conn(
    conn: &Connection,
    query: &LibraryQuery,
    search_raw: &str,
    library_revision: i64,
) -> DbResult<QueryWindowSnapshot> {
    let candidate_ids = query_search_candidate_rowids(conn, search_raw, i64::MAX as usize)?;
    if candidate_ids.is_empty() {
        return Ok(QueryWindowSnapshot {
            rowids: Arc::from(Vec::new()),
            total: 0,
            total_duration: 0.0,
            anchor_index: None,
            letter_offsets: Vec::new(),
            library_revision,
        });
    }

    let prepared_q = PreparedSearchQuery::prepare(search_raw);
    let mut scored: Vec<(i64, f64, f64, String)> = Vec::with_capacity(candidate_ids.len());
    for chunk in candidate_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut where_parts = vec![format!("t.rowid_seq IN ({placeholders})")];
        let mut params: Vec<Value> = chunk.iter().map(|id| Value::from(*id)).collect();
        append_non_search_filters(query, &mut where_parts, &mut params);

        let sql = format!(
            "SELECT t.rowid_seq, t.title, t.artist, t.album, t.file_name,
                    t.pinyin_title, t.pinyin_artist, t.pinyin_album,
                    t.play_count, t.is_favorite, t.duration, t.index_letter
             FROM tracks t WHERE {}",
            where_parts.join(" AND ")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, f64>(10)?,
                r.get::<_, String>(11)?,
            ))
        })?;
        for row in rows {
            let (rid, title, artist, album, file_name, py_t, py_a, py_al, plays, fav, dur, letter) =
                row?;
            let fields = PreparedSearchFields::from_metadata(
                &title,
                &artist,
                &album,
                &file_name,
                Some(&py_t),
                Some(&py_a),
                Some(&py_al),
                plays,
                fav != 0,
            );
            let score = score_prepared_search_relevance(&prepared_q, &fields);
            if score > 0.0 {
                scored.push((rid, score, dur, letter));
            }
        }
    }

    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut rowids = Vec::with_capacity(scored.len());
    let mut total_duration = 0.0_f64;
    let mut letter_counts: BTreeMap<char, (usize, usize)> = BTreeMap::new();
    for (idx, (rid, _, dur, letter_str)) in scored.into_iter().enumerate() {
        rowids.push(rid);
        total_duration += dur;
        let letter = letter_str
            .chars()
            .next()
            .filter(|c| c.is_ascii_uppercase())
            .unwrap_or('#');
        letter_counts
            .entry(letter)
            .and_modify(|(_, count)| *count += 1)
            .or_insert((idx, 1));
    }

    let anchor_index = resolve_anchor_index(conn, query.anchor_id.as_deref(), &rowids)?;
    let total = rowids.len();
    Ok(QueryWindowSnapshot {
        rowids: Arc::from(rowids),
        total,
        total_duration,
        anchor_index,
        letter_offsets: build_letter_offsets(letter_counts),
        library_revision,
    })
}

fn indexed_filters(query: &LibraryQuery) -> (String, Vec<Value>) {
    let mut where_parts = Vec::new();
    let mut params = Vec::new();
    append_non_search_filters(query, &mut where_parts, &mut params);

    let where_clause = if where_parts.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_parts.join(" AND "))
    };
    (where_clause, params)
}

fn build_indexed_snapshot_sql(query: &LibraryQuery) -> (String, Vec<Value>) {
    let (where_clause, params) = indexed_filters(query);
    let order_by = snapshot_order_by(query.sort, query.direction);
    let sql = format!(
        "SELECT t.rowid_seq, t.index_letter, t.duration FROM tracks t {where_clause} {order_by}"
    );
    (sql, params)
}

/// Read totals and bounded track previews at the same library revision. All three
/// previews share the indexed filters; only the table preview uses the requested sort.
pub fn query_library_overview(
    db: &TwilightDb,
    query: &LibraryQuery,
    include_device_recent: bool,
) -> DbResult<LibraryOverview> {
    let (where_clause, params) = preview_filters(query)?;
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let library_revision = get_browse_revision_conn(&tx, "library")?;
        let (total, total_duration) = tx.query_row(
            &format!("SELECT COUNT(*), COALESCE(SUM(t.duration), 0) FROM tracks t {where_clause}"),
            params_from_iter(&params),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let preview = |sort, direction, limit| {
            read_track_preview(&tx, &where_clause, &params, sort, direction, limit)
        };
        let tracks = preview(query.sort, query.direction, 24)?;
        let added_tracks = preview(LibrarySort::AddedAt, SortDirection::Asc, 30)?;
        let device_recent = include_device_recent
            .then(|| read_device_recent(&tx, &where_clause, &params))
            .transpose()?;
        tx.commit()?;
        Ok(LibraryOverview {
            library_revision,
            total,
            total_duration,
            tracks,
            added_tracks,
            device_recent,
        })
    })
}

/// Read device history alone when switching the recent scope, without recomputing totals.
pub fn query_device_recent(db: &TwilightDb) -> DbResult<Vec<TrackRecord>> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let tracks = read_device_recent(&tx, "", &[])?;
        tx.commit()?;
        Ok(tracks)
    })
}

fn read_device_recent(
    conn: &Connection,
    where_clause: &str,
    params: &[Value],
) -> DbResult<Vec<TrackRecord>> {
    // LastPlayed + Desc means oldest first. Unplayed rows consume slots in the
    // original 100-row window, so exclude them only after applying LIMIT.
    let order = snapshot_order_by(LibrarySort::LastPlayed, SortDirection::Desc);
    let sql = format!(
        "SELECT t.rowid_seq, t.last_played_at FROM tracks t {where_clause} {order} LIMIT 100"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(params))?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        if row.get::<_, i64>(1)? > 0 {
            ids.push(row.get(0)?);
        }
    }
    hydrate_rowids_in_order(conn, &ids)
}

fn preview_filters(query: &LibraryQuery) -> DbResult<(String, Vec<Value>)> {
    if query.search.as_deref().is_some_and(|s| !s.trim().is_empty())
        || query.anchor_id.as_deref().is_some_and(|s| !s.trim().is_empty())
    {
        return Err(DbError::invalid_arg("search and anchors require a full library snapshot"));
    }
    Ok(indexed_filters(query))
}

/// A standalone indexed prefix without totals or letter buckets.
pub fn query_track_preview(
    db: &TwilightDb,
    query: &LibraryQuery,
    limit: usize,
) -> DbResult<Vec<TrackRecord>> {
    let (where_clause, params) = preview_filters(query)?;
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let tracks = read_track_preview(&tx, &where_clause, &params, query.sort, query.direction, limit)?;
        tx.commit()?;
        Ok(tracks)
    })
}

fn read_track_preview(
    conn: &Connection,
    where_clause: &str,
    params: &[Value],
    sort: LibrarySort,
    direction: SortDirection,
    limit: usize,
) -> DbResult<Vec<TrackRecord>> {
    let order = snapshot_order_by(sort, direction);
    let limit = limit.min(LIBRARY_MAX_PAGE_SIZE);
    let sql = format!("SELECT t.rowid_seq FROM tracks t {where_clause} {order} LIMIT {limit}");
    let ids = conn.prepare_cached(&sql)?
        .query_map(params_from_iter(params), |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    hydrate_rowids_in_order(conn, &ids)
}

fn snapshot_order_by(sort: LibrarySort, direction: SortDirection) -> String {
    let dir = match direction {
        SortDirection::Asc => "ASC",
        SortDirection::Desc => "DESC",
    };
    match sort {
        LibrarySort::Title => format!("ORDER BY t.sort_title_blob {dir}, t.rowid_seq {dir}"),
        LibrarySort::Artist => format!(
            "ORDER BY t.sort_artist_blob {dir}, t.sort_album_blob {dir}, t.disc_number ASC, t.track_number ASC, t.rowid_seq {dir}"
        ),
        LibrarySort::Album => format!(
            "ORDER BY t.sort_album_blob {dir}, t.disc_number ASC, t.track_number ASC, t.rowid_seq {dir}"
        ),
        LibrarySort::Duration => {
            format!("ORDER BY t.duration {dir}, t.sort_title_blob ASC, t.rowid_seq ASC")
        }
        LibrarySort::SampleRate => {
            format!("ORDER BY t.sample_rate {dir}, t.sort_title_blob ASC, t.rowid_seq ASC")
        }
        LibrarySort::AddedAt => {
            let d = if matches!(direction, SortDirection::Asc) {
                "DESC"
            } else {
                "ASC"
            };
            format!("ORDER BY t.added_at {d}, t.rowid_seq ASC")
        }
        LibrarySort::LastPlayed => {
            let d = if matches!(direction, SortDirection::Asc) {
                "DESC"
            } else {
                "ASC"
            };
            format!("ORDER BY t.last_played_at {d}, t.rowid_seq ASC")
        }
        LibrarySort::PlayCount => {
            let d = if matches!(direction, SortDirection::Asc) {
                "DESC"
            } else {
                "ASC"
            };
            format!("ORDER BY t.play_count {d}, t.rowid_seq ASC")
        }
        LibrarySort::RowOrder => format!("ORDER BY t.rowid_seq {dir}"),
    }
}
fn append_non_search_filters(
    query: &LibraryQuery,
    where_parts: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    if let Some(ref artist_key) = query.artist_key {
        where_parts.push(
            "EXISTS (SELECT 1 FROM track_artist_credits c WHERE c.track_id = t.id AND c.artist_key = ?)"
                .to_string(),
        );
        params.push(Value::from(artist_key.clone()));
    }
    if let Some(ref album_key) = query.album_key {
        where_parts.push("t.album_key = ?".to_string());
        params.push(Value::from(album_key.clone()));
    }
    if let Some(ref genre) = query.genre {
        where_parts.push("library_has_genre(t.genre, ?, ?) = 1".to_string());
        params.push(Value::from(genre.clone()));
        params.push(Value::from(crate::identity::normalize_genre_separators(
            query.genre_separators.as_deref().unwrap_or_default(),
        )));
    }
    if let Some(ref dir) = query.dir_path {
        let norm = normalize_portable_library_path(dir);
        if let Some(roots) = &query.folder_roots {
            where_parts.push("te_folder_member(te_folder_directory(t.portable_path,(SELECT json_extract(e.source_payload_json,'$.dir') FROM track_ext e WHERE e.track_id=t.id),?),?,?)".into());
            params.push(Value::from(serde_json::json!(roots).to_string()));
            params.push(Value::from(crate::folder_browse::key(dir)));
            params.push(Value::Integer(i64::from(!roots.is_empty())));
        } else {
            where_parts.push("(t.dir_path = ? OR instr(t.dir_path, ?) = 1)".into());
            params.push(Value::from(norm.clone()));
            params.push(Value::from(format!("{norm}/")));
        }
    }
    if let Some(ref source) = query.source {
        where_parts.push("t.source = ?".to_string());
        params.push(Value::from(source.clone()));
    }
    if query.favorites_only {
        where_parts.push("t.is_favorite = 1".to_string());
    }
    if query.hi_res_only {
        where_parts.push("t.is_hi_res = 1".to_string());
    }
    if query.lossless_only {
        where_parts.push("t.is_lossless = 1".to_string());
    }
    if let Some(min_rating) = query.min_rating {
        where_parts.push("t.rating_steps >= ?".to_string());
        params.push(Value::from(min_rating));
    }
    if let Some(ref tag_id) = query.tag_id {
        where_parts.push(
            "EXISTS (SELECT 1 FROM personal_tag_assignments pta WHERE pta.tag_id = ? AND (pta.target_key = t.logical_track_key OR pta.target_key = t.id))"
                .to_string(),
        );
        params.push(Value::from(tag_id.clone()));
    }
    if let Some(letter) = query.letter {
        let up = if letter.is_ascii_alphabetic() {
            letter.to_ascii_uppercase().to_string()
        } else {
            "#".to_string()
        };
        where_parts.push("t.index_letter = ?".to_string());
        params.push(Value::from(up));
    }
}

fn resolve_anchor_index(
    conn: &Connection,
    anchor_id: Option<&str>,
    rowids: &[i64],
) -> DbResult<Option<usize>> {
    let Some(id) = anchor_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let rid: Option<i64> = conn
        .query_row(
            "SELECT rowid_seq FROM tracks WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(target_rid) = rid else {
        return Ok(None);
    };
    Ok(rowids.iter().position(|&x| x == target_rid))
}

fn build_letter_offsets(counts: BTreeMap<char, (usize, usize)>) -> Vec<LetterOffset> {
    let mut out: Vec<LetterOffset> = counts
        .into_iter()
        .map(|(letter, (offset, count))| LetterOffset {
            letter,
            offset,
            count,
        })
        .collect();
    out.sort_by_key(|item| {
        if item.letter == '#' {
            (1u8, '#')
        } else {
            (0u8, item.letter)
        }
    });
    out
}

pub(crate) fn hydrate_rowids_in_order(
    conn: &Connection,
    rowids: &[i64],
) -> DbResult<Vec<TrackRecord>> {
    if rowids.is_empty() {
        return Ok(Vec::new());
    }
    let mut by_id: HashMap<i64, TrackRecord> = HashMap::with_capacity(rowids.len());
    for chunk in rowids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql =
            format!("{TRACK_SELECT_COLS} FROM tracks t WHERE t.rowid_seq IN ({placeholders})");
        let mut stmt = conn.prepare(&sql)?;
        let params: Vec<Value> = chunk.iter().map(|id| Value::from(*id)).collect();
        let rows = stmt.query_map(params_from_iter(params), row_to_track_record)?;
        for row in rows {
            let rec = row?;
            by_id.insert(rec.rowid_seq, rec);
        }
    }
    let mut ordered = Vec::with_capacity(rowids.len());
    for rid in rowids {
        if let Some(rec) = by_id.remove(rid) {
            ordered.push(rec);
        }
    }
    Ok(ordered)
}

pub(crate) const TRACK_SELECT_COLS: &str = "
SELECT
    t.rowid_seq, t.id, t.file_key, t.version, t.source, t.source_track_id,
    t.logical_track_key, t.recording_key, t.recording_version_hint, t.album_key,
    t.title, t.artist, t.album, t.album_artist, t.genre, t.composer,
    t.year, t.release_date, t.track_number, t.disc_number, t.duration,
    t.sample_rate, t.bits_per_sample, t.channels, t.bitrate, t.codec,
    t.is_lossless, t.is_hi_res, t.cue_sheet_key, t.cue_track_no,
    t.cue_start_sec, t.cue_end_sec, t.sacd_iso_track,
    t.portable_path, t.dir_path, t.file_name,
    t.cover_ref, t.cover_source, t.lyrics_path, t.index_letter,
    t.added_at, t.updated_at, t.play_count, t.last_played_at,
    t.is_favorite, t.rating_steps,
    CASE WHEN t.source='local' THEN (SELECT json_group_array(json_array(artist_key,artist_name) ORDER BY ord)
        FROM track_artist_credits WHERE track_id=t.id AND role='primary') ELSE '[]' END AS local_artist_links
";

pub(crate) fn row_to_track_record(r: &rusqlite::Row<'_>) -> rusqlite::Result<TrackRecord> {
    Ok(TrackRecord {
        rowid_seq: r.get(0)?,
        id: r.get(1)?,
        file_key: r.get(2)?,
        version: r.get(3)?,
        source: r.get(4)?,
        source_track_id: r.get(5)?,
        logical_track_key: r.get(6)?,
        recording_key: r.get(7)?,
        recording_version_hint: r.get(8)?,
        album_key: r.get(9)?,
        title: r.get(10)?,
        artist: r.get(11)?,
        local_artist_links: serde_json::from_str(&r.get::<_, String>("local_artist_links")?)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(46, rusqlite::types::Type::Text, Box::new(e)))?,
        album: r.get(12)?,
        album_artist: r.get(13)?,
        genre: r.get(14)?,
        composer: r.get(15)?,
        year: r.get(16)?,
        release_date: r.get(17)?,
        track_number: r.get(18)?,
        disc_number: r.get(19)?,
        duration: r.get(20)?,
        sample_rate: r.get(21)?,
        bits_per_sample: r.get(22)?,
        channels: r.get(23)?,
        bitrate: r.get(24)?,
        codec: r.get(25)?,
        is_lossless: r.get::<_, i64>(26)? != 0,
        is_hi_res: r.get::<_, i64>(27)? != 0,
        cue_sheet_key: r.get(28)?,
        cue_track_no: r.get(29)?,
        cue_start_sec: r.get(30)?,
        cue_end_sec: r.get(31)?,
        sacd_iso_track: r.get(32)?,
        portable_path: r.get(33)?,
        dir_path: r.get(34)?,
        file_name: r.get(35)?,
        cover_ref: r.get(36)?,
        cover_source: r.get(37)?,
        lyrics_path: r.get(38)?,
        index_letter: r.get(39)?,
        added_at: r.get(40)?,
        updated_at: r.get(41)?,
        play_count: r.get(42)?,
        last_played_at: r.get(43)?,
        is_favorite: r.get::<_, i64>(44)? != 0,
        rating_steps: r.get(45)?,
    })
}

/// Collection kind for [`browse_collections`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CollectionKind {
    /// Grouped albums (`albums` table).
    Albums,
    /// Credited artists (`artists` table).
    Artists,
    /// Folders grouped by `dir_path`.
    Folders,
    /// Genres extracted from `tracks.genre`.
    Genres,
}

/// Paginated browse helper for Albums, Artists, Folders, and Genres with A-Z/# offsets.
pub fn browse_collections(
    db: &TwilightDb,
    kind: CollectionKind,
    search: Option<&str>,
    offset: usize,
    limit: usize,
) -> DbResult<LibraryCollectionPage> {
    browse_collections_with_genre_separators(
        db,
        kind,
        search,
        offset,
        limit,
        crate::identity::DEFAULT_GENRE_SEPARATORS,
    )
}

/// Collection browsing with the same effective separators as the track query.
pub fn browse_collections_with_genre_separators(
    db: &TwilightDb,
    kind: CollectionKind,
    search: Option<&str>,
    offset: usize,
    limit: usize,
    genre_separators: &str,
) -> DbResult<LibraryCollectionPage> {
    let capped = limit.clamp(1, LIBRARY_MAX_PAGE_SIZE);
    let q = search.map(str::trim).unwrap_or("").to_lowercase();
    db.read(|conn| {
        let all: Vec<LibraryCollectionSummary> = match kind {
            CollectionKind::Albums => {
                let mut stmt = conn.prepare_cached(
                    "SELECT album_key, title, album_artist, track_count, total_duration, cover_ref, index_letter
                     FROM albums ORDER BY sort_title_blob ASC, album_key ASC",
                )?;
                stmt.query_map([], |r| {
                    Ok(LibraryCollectionSummary {
                        key: r.get(0)?,
                        name: r.get(1)?,
                        subtitle: r.get(2)?,
                        track_count: r.get(3)?,
                        album_count: 1,
                        total_duration: r.get(4)?,
                        cover_ref: r.get(5)?,
                        index_letter: r.get(6)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            }
            CollectionKind::Artists => {
                let mut stmt = conn.prepare_cached(
                    "SELECT artist_key, name, track_count, album_count, cover_ref, index_letter
                     FROM artists ORDER BY sort_name_blob ASC, artist_key ASC",
                )?;
                stmt.query_map([], |r| {
                    Ok(LibraryCollectionSummary {
                        key: r.get(0)?,
                        name: r.get(1)?,
                        subtitle: String::new(),
                        track_count: r.get(2)?,
                        album_count: r.get(3)?,
                        total_duration: 0.0,
                        cover_ref: r.get(4)?,
                        index_letter: r.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            }
            CollectionKind::Folders => {
                let mut stmt = conn.prepare_cached(
                    "SELECT dir_path, COUNT(*), COALESCE(SUM(duration), 0.0), MAX(cover_ref)
                     FROM tracks WHERE dir_path <> '' GROUP BY dir_path ORDER BY dir_path ASC",
                )?;
                stmt.query_map([], |r| {
                    let dir: String = r.get(0)?;
                    let label = Path::new(&dir)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&dir)
                        .to_string();
                    let letter = collection_index_letter(&label).to_string();
                    Ok(LibraryCollectionSummary {
                        key: dir.clone(),
                        name: label,
                        subtitle: dir,
                        track_count: r.get(1)?,
                        album_count: 0,
                        total_duration: r.get(2)?,
                        cover_ref: r.get(3)?,
                        index_letter: letter,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            }
            CollectionKind::Genres => read_genre_collections(conn, genre_separators)?
                .into_iter()
                .map(|(summary, _)| summary)
                .collect(),
        };

        let filtered: Vec<LibraryCollectionSummary> = if q.is_empty() {
            all
        } else {
            all.into_iter()
                .filter(|item| {
                    item.name.to_lowercase().contains(&q)
                        || item.subtitle.to_lowercase().contains(&q)
                })
                .collect()
        };

        let mut letter_counts: BTreeMap<char, (usize, usize)> = BTreeMap::new();
        for (idx, item) in filtered.iter().enumerate() {
            let c = item
                .index_letter
                .chars()
                .next()
                .filter(|ch| ch.is_ascii_uppercase())
                .unwrap_or('#');
            letter_counts
                .entry(c)
                .and_modify(|(_, count)| *count += 1)
                .or_insert((idx, 1));
        }

        let total = filtered.len();
        let start = offset.min(total);
        let end = (start + capped).min(total);
        Ok(LibraryCollectionPage {
            offset: start,
            total,
            items: filtered[start..end].to_vec(),
            letter_offsets: build_letter_offsets(letter_counts),
        })
    })
}

/// Detects duplicate tracks across the library (exact file content hash and compatible logical
/// tracks within the `8.0s` duration window).
pub fn scan_library_duplicates(db: &TwilightDb) -> DbResult<Vec<DuplicateGroup>> {
    db.read(|conn| {
        let mut groups = Vec::new();
        let mut hash_stmt = conn.prepare_cached(
            "SELECT f.content_hash, t.id
             FROM physical_files f
             JOIN tracks t ON t.file_key = f.file_key
             WHERE f.content_hash IS NOT NULL AND f.content_hash <> ''
             ORDER BY f.content_hash, t.id",
        )?;
        let mut by_hash: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in
            hash_stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        {
            let (hash, id) = row?;
            by_hash.entry(hash).or_default().push(id);
        }
        for (hash, ids) in by_hash {
            if ids.len() > 1 {
                groups.push(DuplicateGroup {
                    group_key: format!("hash:{hash}"),
                    kind: DuplicateKind::ExactHash,
                    track_ids: ids,
                });
            }
        }

        let mut logic_stmt = conn.prepare_cached(
            "SELECT logical_track_key, id, duration
             FROM tracks
             WHERE logical_track_key LIKE 'logic:%'
             ORDER BY logical_track_key, duration, id",
        )?;
        let mut by_logic: BTreeMap<String, Vec<(String, f64)>> = BTreeMap::new();
        for row in logic_stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })? {
            let (lkey, id, dur) = row?;
            by_logic.entry(lkey).or_default().push((id, dur));
        }
        for (lkey, members) in by_logic {
            if members.len() < 2 {
                continue;
            }
            let base_dur = members[0].1;
            let compatible: Vec<String> = members
                .into_iter()
                .filter(|(_, d)| can_share_logical_track(Some(base_dur), Some(*d)))
                .map(|(id, _)| id)
                .collect();
            if compatible.len() > 1 {
                groups.push(DuplicateGroup {
                    group_key: lkey,
                    kind: DuplicateKind::LogicalTrack,
                    track_ids: compatible,
                });
            }
        }
        Ok(groups)
    })
}

fn split_path_components(portable: &str) -> (String, String, String) {
    if portable.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let (dir, name) = match portable.rfind('/') {
        Some(idx) => (&portable[..idx], &portable[idx + 1..]),
        None => ("", portable),
    };
    let ext = match name.rfind('.') {
        Some(idx) if idx + 1 < name.len() => name[idx + 1..].to_lowercase(),
        _ => String::new(),
    };
    (dir.to_string(), name.to_string(), ext)
}

pub(crate) fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A projected collection is not necessarily a tracks.album_key / artist_key: one release can
/// span several folders, and a credited artist can be one of several contributors to a recording.
#[derive(Clone, Debug)]
pub struct CollectionMemberFacts {
    pub album_count: usize,
    pub duration_sec: f64,
    pub formats: Vec<String>,
    pub quality_label: Option<String>,
    pub release_date: Option<String>,
    /// The canonical first album track supplies the summary genre even when filtered out.
    pub album_genre: Option<String>,
    /// The first loaded table page, in the selected display order.
    pub sample_genres: Vec<String>,
}

impl CollectionMemberFacts {
    pub fn album_genres(&self, separators: &str) -> Vec<String> {
        collect_album_genres(self.album_genre.as_deref(), self.sample_genres.iter().map(String::as_str), separators)
    }
}

pub fn collect_album_genres<'a>(summary: Option<&'a str>, samples: impl IntoIterator<Item=&'a str>, separators: &str) -> Vec<String> {
        let mut genres = Vec::new();
        for raw in summary.into_iter().chain(samples) {
            for genre in crate::identity::split_genre_values_with_separators(raw, separators) {
                if genre != "未知" && !genres.contains(&genre) {
                    genres.push(genre);
                    if genres.len() == 6 { return genres; }
                }
            }
        }
        genres
}

pub struct CollectionMemberWindow {
    pub versioned_members:bool,
    pub history_revision: Option<i64>,
    pub snapshot: QueryWindowSnapshot,
    pub ids: Vec<String>,
    pub versions: crate::music_search::VersionStamp,
    pub facts: CollectionMemberFacts,
}

pub fn collection_member_window(
    db: &TwilightDb,
    members: &[String],
    revision: i64,
    search: &str,
    sort: Option<(LibrarySort, SortDirection)>,
) -> DbResult<CollectionMemberWindow> {
    member_window(db, Some((members, revision)), search, sort, None, None)
}

pub fn album_member_window(
    db: &TwilightDb,
    members: &[String],
    revision: i64,
    search: &str,
    state: &crate::album_view::AlbumViewState,
) -> DbResult<CollectionMemberWindow> {
    member_window(db, Some((members, revision)), search, None, Some(state), None)
}
/// The main Electron song table uses the same sort and filter contract as an
/// album, but targets the whole local catalog rather than a materialized ID list.
pub fn catalog_table_window(db: &TwilightDb, search: &str, state: &crate::album_view::AlbumViewState) -> DbResult<CollectionMemberWindow> {
    member_window(db, None, search, None, Some(state), None)
}
pub fn folder_table_window(db:&TwilightDb, path:&str, roots:&[String], search:&str, state:&crate::album_view::AlbumViewState) -> DbResult<CollectionMemberWindow> {
    member_window(db,None,search,None,Some(state),Some((path,roots)))
}
fn member_window(
    db: &TwilightDb,
    members: Option<(&[String], i64)>,
    search: &str,
    sort: Option<(LibrarySort, SortDirection)>,
    album: Option<&crate::album_view::AlbumViewState>,
    folder: Option<(&str,&[String])>,
) -> DbResult<CollectionMemberWindow> {
    use crate::album_view::{AlbumSort as A, ValueOrder};
    let order = sort
        .map(|(field, dir)| snapshot_order_by(field, dir))
        .unwrap_or_else(|| "ORDER BY CAST(m.key AS INTEGER)".into());
    let filter = crate::search_relevance::normalize(search);
    let (from, seq) = if members.is_some() {
        ("json_each(?1) m JOIN tracks t ON t.id=m.value", "m.key")
    } else { ("tracks t", "t.rowid_seq") };
    let order = if members.is_none() { "ORDER BY t.rowid_seq".to_string() } else { order };
    let scope = if folder.is_some() {"WHERE te_folder_member(te_folder_directory(t.portable_path,json_extract(e.source_payload_json,'$.dir'),?1),?2,?3)"} else {""};
    let sql = format!(
        "SELECT t.id,t.rowid_seq,t.duration,t.index_letter,t.album_key,
                t.title,t.artist,t.album,t.file_name,t.pinyin_title,t.pinyin_artist,t.pinyin_album,
                t.codec,COALESCE(NULLIF(t.release_date,''),CAST(t.year AS TEXT)),{seq},t.sample_rate,t.bits_per_sample,COALESCE(NULLIF(json_extract(e.source_payload_json,'$.dir'),''),t.dir_path),t.added_at,t.disc_number,t.track_number,t.genre
         FROM {from} LEFT JOIN track_ext e ON e.track_id=t.id {scope} {order}"
    );
    let params = if let Some((path,roots))=folder {
        vec![Value::Text(serde_json::json!(roots).to_string()),Value::Text(crate::folder_browse::key(path)),Value::Integer(i64::from(!roots.is_empty()))]
    } else { members.map(|(ids,_)|serde_json::to_string(ids)).transpose()?.into_iter().map(Value::Text).collect() };
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let library_revision = get_browse_revision_conn(&tx, "library")?;
        if let Some((_,revision))=members && library_revision != revision {
            return Err(DbError::StaleRevision {
                expected: revision,
                actual: library_revision,
            });
        }
        let versions = crate::music_search::read_versions(&tx)?.0;
        let history_revision = if album.is_some_and(|s| s.sort_key == A::LastPlayed) {
            Some(get_browse_revision_conn(&tx, "albumHistory")?)
        } else {
            None
        };
        let history = if album.is_some_and(|s| s.sort_key == A::LastPlayed) {
            crate::album_view::last_played(&tx)?
        } else {
            Default::default()
        };
        let mut sorted = Vec::new();
        let mut ids = Vec::new();
        let mut rowids = Vec::new();
        let mut albums = HashSet::new();
        let mut formats = BTreeMap::<String, usize>::new();
        let mut quality_label: Option<(usize, String)> = None;
        let mut date: Option<(usize, String)> = None;
        let mut letter_counts = BTreeMap::new();
        let mut duration = 0.;
        let mut full_duration = 0.;
        let mut album_genre: Option<(usize, String)> = None;
        let mut genres_by_id = HashMap::new();
        {
            let mut stmt = tx.prepare(&sql)?;
            let mut rows = stmt.query(params_from_iter(params.iter()))?;
            let mut visited = 0usize;
            while let Some(r) = rows.next()? {
                visited += 1;
                albums.insert(r.get::<_, String>(4)?);
                let dur = r.get::<_, f64>(2)?;
                full_duration += dur;
                let index = r.get::<_, usize>(14)?;
                if members.is_some() && album.is_some() {
                    let genre = r.get::<_, String>(21)?;
                    if album_genre.as_ref().is_none_or(|(n, _)| index < *n) {
                        album_genre = Some((index, genre.clone()));
                    }
                    genres_by_id.insert(r.get::<_, String>(0)?, genre);
                }
                let codec = r.get::<_, String>(12)?;
                let filename = r.get::<_, String>(8)?;
                let format = if codec.trim().is_empty() {
                    Path::new(&filename)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                } else {
                    codec.trim()
                }
                .to_ascii_uppercase();
                if quality_label.as_ref().is_none_or(|(n, _)| index < *n) {
                    let mut label =
                        crate::album_view::quality_label(&codec, r.get(15)?, r.get(16)?);
                    if label.is_empty() && format.len() <= 5 {
                        label = format.clone();
                    }
                    if !label.is_empty() {
                        quality_label = Some((index, label));
                    }
                }
                if !format.is_empty() {
                    formats
                        .entry(format)
                        .and_modify(|n| *n = (*n).min(index))
                        .or_insert(index);
                }
                if date.as_ref().is_none_or(|(n, _)| index < *n)
                    && let Some(raw) = r.get::<_, Option<String>>(13)?
                    && !raw.is_empty()
                {
                    date = Some((index, raw));
                }
                if !filter.is_empty() {
                    let mut matches = false;
                    for column in [5, 6, 7, 9, 10, 11] {
                        let raw = r.get::<_, String>(column)?;
                        matches = if column < 9 {
                            crate::search_relevance::normalize(&raw).contains(&filter)
                        } else {
                            raw.contains(&filter)
                        };
                        if matches {
                            break;
                        }
                    }
                    if !matches {
                        continue;
                    }
                }
                let letter = r
                    .get::<_, String>(3)?
                    .chars()
                    .next()
                    .filter(char::is_ascii_uppercase)
                    .unwrap_or('#');
                let id = r.get::<_, String>(0)?;
                let rid = r.get::<_, i64>(1)?;
                if let Some(state) = album {
                    let f = &state.filters;
                    let sr = r.get::<_, Option<i64>>(15)?.unwrap_or(0);
                    let depth = r.get::<_, Option<i64>>(16)?.unwrap_or(0);
                    let fmt = codec.trim().to_ascii_lowercase();
                    if (f.lossless
                        && depth < 16
                        && !matches!(
                            fmt.as_str(),
                            "flac"
                                | "alac"
                                | "wav"
                                | "wave"
                                | "aiff"
                                | "aif"
                                | "ape"
                                | "wv"
                                | "dsf"
                                | "dff"
                                | "mqa"
                        ))
                        || (f.dsd && !matches!(fmt.as_str(), "dsf" | "dff" | "dsd" | "sacd iso"))
                        || f.sample_rate.is_some_and(|v| v != sr)
                        || f.bit_depth.is_some_and(|v| v != depth)
                        || f.provider.as_ref().is_some_and(|v| v != "local")
                        || (if let Some(folder) = &f.folder {
                            crate::album_view::folder_key(folder)
                                != crate::album_view::folder_key(&r.get::<_, String>(17)?)
                        } else {
                            false
                        })
                    {
                        continue;
                    }
                    let value = match state.sort_key {
                        A::Playlist => ValueOrder::Integer(rid),
                        A::Title => ValueOrder::Text(r.get(5)?),
                        A::Artist => ValueOrder::Text(r.get(6)?),
                        A::Album => ValueOrder::Text(r.get(7)?),
                        A::Format => ValueOrder::Text(codec),
                        A::Duration => ValueOrder::Number(dur),
                        A::SampleRate => ValueOrder::Integer(sr),
                        A::AddedAt => ValueOrder::Integer(r.get(18)?),
                        A::LastPlayed => ValueOrder::Integer(*history.get(&id).unwrap_or(&0)),
                        A::TrackNumber => ValueOrder::Track(
                            r.get::<_, Option<i64>>(19)?
                                .filter(|n| *n > 0)
                                .unwrap_or(i64::MAX),
                            r.get::<_, Option<i64>>(20)?
                                .filter(|n| *n > 0)
                                .unwrap_or(i64::MAX),
                            filename,
                            r.get(5)?,
                        ),
                    };
                    sorted.push((value, rid, id, letter));
                    duration += dur;
                    continue;
                }
                letter_counts
                    .entry(letter)
                    .and_modify(|(_, n)| *n += 1)
                    .or_insert((ids.len(), 1));
                ids.push(r.get(0)?);
                rowids.push(r.get(1)?);
                duration += dur;
            }
            if members.is_some_and(|(ids,_)|visited!=ids.len()) {
                return Err(DbError::invalid_arg("集合成员已变化，请返回搜索结果"));
            }
        }
        if let Some(state) = album {
            sorted.sort_by(|a, b| {
                let ord = a.0.cmp(&b.0);
                let ord = if state.sort_direction == SortDirection::Desc && (members.is_some() || state.sort_key != A::Playlist) {
                    ord.reverse()
                } else {
                    ord
                };
                ord.then(a.1.cmp(&b.1))
            });
            for (_, rid, id, letter) in sorted {
                letter_counts
                    .entry(letter)
                    .and_modify(|(_, n)| *n += 1)
                    .or_insert((ids.len(), 1));
                rowids.push(rid);
                ids.push(id);
            }
        }
        tx.commit()?;
        let mut formats = formats.into_iter().collect::<Vec<_>>();
        formats.sort_by_key(|(_, n)| *n);
        let sample_genres = ids.iter().take(LIBRARY_PAGE_SIZE)
            .filter_map(|id| genres_by_id.remove(id)).collect();
        Ok(CollectionMemberWindow {
            versioned_members:members.is_some(),
            history_revision,
            snapshot: QueryWindowSnapshot {
                total: ids.len(),
                rowids: Arc::from(rowids),
                total_duration: duration,
                anchor_index: None,
                letter_offsets: build_letter_offsets(letter_counts),
                library_revision,
            },
            ids,
            versions,
            facts: CollectionMemberFacts {
                album_count: albums.len(),
                duration_sec: full_duration,
                quality_label: quality_label.map(|(_, s)| s),
                formats: formats.into_iter().map(|(f, _)| f).collect(),
                release_date: date.map(|(_, d)| d),
                album_genre: album_genre.map(|(_, g)| g).filter(|g| !g.is_empty()),
                sample_genres,
            },
        })
    })
}

// =========================================================================
// M1c Maintenance Persistence: Loudness, Duplicates, Health & Batch Tags
// =========================================================================

/// Loudness measurement update payload persisted into `physical_files` and `track_ext`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLoudnessUpdate {
    pub file_key: String,
    pub track_id: String,
    pub replaygain_track_db: Option<f64>,
    pub replaygain_album_db: Option<f64>,
    pub lufs_integrated: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub dynamic_range: Option<f64>,
    pub replaygain_json: Option<String>,
}

/// Local track + cached loudness measurement row returned by [`list_tracks_for_loudness`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessTrackRow {
    pub track_id: String,
    pub file_key: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_key: String,
    pub size: i64,
    pub mtime_ms: i64,
    pub duration: f64,
    pub cue_start_sec: Option<f64>,
    pub cue_end_sec: Option<f64>,
    pub lufs_integrated: Option<f64>,
    pub replaygain_track_db: Option<f64>,
    pub replaygain_album_db: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub dynamic_range: Option<f64>,
}

fn validate_finite_loudness(value: Option<f64>) -> DbResult<Option<f64>> {
    match value {
        Some(v) if !v.is_finite() => Err(DbError::invalid_arg("non-finite loudness measurement")),
        other => Ok(other),
    }
}

fn json_finite_f64(val: &serde_json::Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(v) = val.get(*key).and_then(|v| v.as_f64())
            && v.is_finite()
        {
            return Some(v);
        }
    }
    None
}

fn parse_cue_loudness_from_json(
    raw: Option<&str>,
) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None, None, None, None);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return (None, None, None, None, None);
    };
    if !val.is_object() {
        return (None, None, None, None, None);
    }
    (
        json_finite_f64(&val, &["trackLufs", "lufsIntegrated"]),
        json_finite_f64(&val, &["trackGainDb", "replaygainTrackDb"]),
        json_finite_f64(&val, &["albumGainDb", "replaygainAlbumDb"]),
        json_finite_f64(&val, &["truePeakDb"]),
        json_finite_f64(&val, &["dynamicRange"]),
    )
}

fn build_cue_replaygain_json(
    raw: Option<&str>,
    rg_track: Option<f64>,
    rg_album: Option<f64>,
    lufs: Option<f64>,
    true_peak: Option<f64>,
    dr: Option<f64>,
) -> Option<String> {
    let mut map = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        },
        None => {
            if rg_track.is_none()
                && rg_album.is_none()
                && lufs.is_none()
                && true_peak.is_none()
                && dr.is_none()
            {
                return None;
            }
            serde_json::Map::new()
        }
    };
    let insert_if_missing = |m: &mut serde_json::Map<String, serde_json::Value>,
                             key: &str,
                             alt: Option<&str>,
                             val: Option<f64>| {
        let Some(v) = val.filter(|x| x.is_finite()) else {
            return;
        };
        let has_key = m.get(key).is_some_and(|x| x.is_number())
            || alt.is_some_and(|a| m.get(a).is_some_and(|x| x.is_number()));
        if !has_key {
            m.insert(key.to_string(), serde_json::json!(v));
        }
    };
    insert_if_missing(&mut map, "trackGainDb", Some("replaygainTrackDb"), rg_track);
    insert_if_missing(&mut map, "albumGainDb", Some("replaygainAlbumDb"), rg_album);
    insert_if_missing(&mut map, "trackLufs", Some("lufsIntegrated"), lufs);
    insert_if_missing(&mut map, "truePeakDb", None, true_peak);
    insert_if_missing(&mut map, "dynamicRange", None, dr);
    Some(serde_json::Value::Object(map).to_string())
}

/// Lists local tracks along with their physical file metadata and any cached loudness measurements.
/// For CUE sub-tracks (`cue_start_sec IS NOT NULL`), reads per-track cached loudness exclusively
/// from `track_ext.replaygain_json` instead of shared `physical_files.*` columns.
pub fn list_tracks_for_loudness(
    db: &TwilightDb,
    track_ids: Option<&[String]>,
) -> DbResult<Vec<LoudnessTrackRow>> {
    if let Some(ids) = track_ids
        && ids.is_empty()
    {
        return Ok(Vec::new());
    }
    let filter_json = track_ids.map(serde_json::to_string).transpose()?;
    db.read(|conn| {
        let map_row = |r: &rusqlite::Row<'_>| {
            let cue_start_sec: Option<f64> = r.get(10)?;
            let cue_end_sec: Option<f64> = r.get(11)?;
            let (lufs_integrated, replaygain_track_db, replaygain_album_db, true_peak_db, dynamic_range) =
                if cue_start_sec.is_some() {
                    let rg_json: Option<String> = r.get(17)?;
                    parse_cue_loudness_from_json(rg_json.as_deref())
                } else {
                    (r.get(12)?, r.get(13)?, r.get(14)?, r.get(15)?, r.get(16)?)
                };
            Ok(LoudnessTrackRow {
                track_id: r.get(0)?,
                file_key: r.get(1)?,
                file_path: r.get(2)?,
                title: r.get(3)?,
                artist: r.get(4)?,
                album: r.get(5)?,
                album_key: r.get(6)?,
                size: r.get(7)?,
                mtime_ms: r.get(8)?,
                duration: r.get(9)?,
                cue_start_sec,
                cue_end_sec,
                lufs_integrated,
                replaygain_track_db,
                replaygain_album_db,
                true_peak_db,
                dynamic_range,
            })
        };
        if let Some(ref raw_ids) = filter_json {
            let mut stmt = conn.prepare_cached(
                "SELECT
                    t.id,
                    t.file_key,
                    COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                    t.title,
                    t.artist,
                    t.album,
                    t.album_key,
                    COALESCE(f.size, 0),
                    COALESCE(f.mtime_ms, 0),
                    t.duration,
                    t.cue_start_sec,
                    t.cue_end_sec,
                    f.lufs_integrated,
                    f.replaygain_track_db,
                    f.replaygain_album_db,
                    f.true_peak_db,
                    f.dynamic_range,
                    e.replaygain_json
                 FROM tracks t
                 LEFT JOIN physical_files f ON f.file_key = t.file_key
                 LEFT JOIN track_ext e ON e.track_id = t.id
                 WHERE t.source = 'local'
                   AND t.id IN (SELECT value FROM json_each(?1))
                 ORDER BY t.album_key ASC, t.disc_number ASC, t.track_number ASC, t.rowid_seq ASC",
            )?;
            let rows = stmt
                .query_map([raw_ids], map_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT
                    t.id,
                    t.file_key,
                    COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                    t.title,
                    t.artist,
                    t.album,
                    t.album_key,
                    COALESCE(f.size, 0),
                    COALESCE(f.mtime_ms, 0),
                    t.duration,
                    t.cue_start_sec,
                    t.cue_end_sec,
                    f.lufs_integrated,
                    f.replaygain_track_db,
                    f.replaygain_album_db,
                    f.true_peak_db,
                    f.dynamic_range,
                    e.replaygain_json
                 FROM tracks t
                 LEFT JOIN physical_files f ON f.file_key = t.file_key
                 LEFT JOIN track_ext e ON e.track_id = t.id
                 WHERE t.source = 'local'
                 ORDER BY t.album_key ASC, t.disc_number ASC, t.track_number ASC, t.rowid_seq ASC",
            )?;
            let rows = stmt
                .query_map([], map_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    })
}

/// Persists finite loudness measurements into `physical_files` (non-CUE tracks only) and
/// `track_ext.replaygain_json` in a single transaction. Rejects any `NaN` or `±Inf` float upfront
/// before mutating SQLite.
pub fn update_track_loudness(
    db: &TwilightDb,
    updates: &[TrackLoudnessUpdate],
) -> DbResult<usize> {
    if updates.is_empty() {
        return Ok(0);
    }
    let mut validated = Vec::with_capacity(updates.len());
    for u in updates {
        let rg_track = validate_finite_loudness(u.replaygain_track_db)?;
        let rg_album = validate_finite_loudness(u.replaygain_album_db)?;
        let lufs = validate_finite_loudness(u.lufs_integrated)?;
        let true_peak = validate_finite_loudness(u.true_peak_db)?;
        let dr = validate_finite_loudness(u.dynamic_range)?;
        validated.push((
            u.file_key.trim(),
            u.track_id.trim(),
            rg_track,
            rg_album,
            lufs,
            true_peak,
            dr,
            u.replaygain_json.as_deref(),
        ));
    }

    let now = now_epoch_ms();
    db.write(|tx| {
        let mut find_track_info =
            tx.prepare_cached("SELECT file_key, cue_start_sec FROM tracks WHERE id = ?1")?;
        let mut upd_pf = tx.prepare_cached(
            "UPDATE physical_files
             SET replaygain_track_db = COALESCE(?2, replaygain_track_db),
                 replaygain_album_db = COALESCE(?3, replaygain_album_db),
                 lufs_integrated = COALESCE(?4, lufs_integrated),
                 true_peak_db = COALESCE(?5, true_peak_db),
                 dynamic_range = COALESCE(?6, dynamic_range),
                 updated_at = ?7
             WHERE file_key = ?1",
        )?;
        let mut upsert_ext = tx.prepare_cached(
            "INSERT INTO track_ext(track_id, replaygain_json)
             SELECT id, ?2 FROM tracks WHERE id = ?1
             ON CONFLICT(track_id) DO UPDATE SET
                 replaygain_json = excluded.replaygain_json",
        )?;

        let mut updated = 0usize;
        for (file_key_raw, track_id, rg_track, rg_album, lufs, true_peak, dr, rg_json) in validated
        {
            let (resolved_file_key, is_cue) = if !track_id.is_empty() {
                let row: Option<(String, Option<f64>)> = find_track_info
                    .query_row([track_id], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                match row {
                    Some((fk, cue_start)) => {
                        let fk_use = if !file_key_raw.is_empty() {
                            file_key_raw.to_string()
                        } else {
                            fk
                        };
                        (fk_use, cue_start.is_some())
                    }
                    None => (file_key_raw.to_string(), false),
                }
            } else {
                (file_key_raw.to_string(), false)
            };

            let pf_changed = if !is_cue && !resolved_file_key.is_empty() {
                upd_pf.execute(params![
                    resolved_file_key,
                    rg_track,
                    rg_album,
                    lufs,
                    true_peak,
                    dr,
                    now,
                ])?
            } else {
                0
            };

            let effective_json = if is_cue {
                build_cue_replaygain_json(rg_json, rg_track, rg_album, lufs, true_peak, dr)
            } else {
                rg_json.map(str::to_string)
            };
            let ext_changed = if !track_id.is_empty()
                && let Some(json_str) = effective_json.as_deref()
            {
                upsert_ext.execute(params![track_id, json_str])?
            } else {
                0
            };

            if pf_changed > 0 || ext_changed > 0 {
                updated += 1;
            }
        }

        drop(find_track_info);
        drop(upd_pf);
        drop(upsert_ext);

        if updated > 0 {
            bump_browse_revision_tx(tx, "library", now)?;
        }
        Ok(updated)
    })
}

/// Clears cached loudness measurements from `physical_files` and `track_ext.replaygain_json`
/// for either the specified `track_ids` or the entire library when `None`.
pub fn clear_loudness_measurements(
    db: &TwilightDb,
    track_ids: Option<&[String]>,
) -> DbResult<usize> {
    if let Some(ids) = track_ids
        && ids.is_empty()
    {
        return Ok(0);
    }
    let filter_json = track_ids.map(serde_json::to_string).transpose()?;
    let now = now_epoch_ms();
    db.write(|tx| {
        let (pf_cleared, ext_cleared) = if let Some(ref raw_ids) = filter_json {
            let pf = tx.execute(
                "UPDATE physical_files
                 SET replaygain_track_db = NULL,
                     replaygain_album_db = NULL,
                     lufs_integrated = NULL,
                     true_peak_db = NULL,
                     dynamic_range = NULL,
                     updated_at = ?2
                 WHERE file_key IN (
                     SELECT DISTINCT file_key
                     FROM tracks
                     WHERE cue_start_sec IS NULL
                       AND file_key <> ''
                       AND id IN (SELECT value FROM json_each(?1))
                 )
                 AND (
                     replaygain_track_db IS NOT NULL
                     OR replaygain_album_db IS NOT NULL
                     OR lufs_integrated IS NOT NULL
                     OR true_peak_db IS NOT NULL
                     OR dynamic_range IS NOT NULL
                 )",
                params![raw_ids, now],
            )?;
            let ext = tx.execute(
                "UPDATE track_ext
                 SET replaygain_json = NULL
                 WHERE track_id IN (SELECT value FROM json_each(?1))
                   AND replaygain_json IS NOT NULL",
                params![raw_ids],
            )?;
            (pf, ext)
        } else {
            let pf = tx.execute(
                "UPDATE physical_files
                 SET replaygain_track_db = NULL,
                     replaygain_album_db = NULL,
                     lufs_integrated = NULL,
                     true_peak_db = NULL,
                     dynamic_range = NULL,
                     updated_at = ?1
                 WHERE replaygain_track_db IS NOT NULL
                    OR replaygain_album_db IS NOT NULL
                    OR lufs_integrated IS NOT NULL
                    OR true_peak_db IS NOT NULL
                    OR dynamic_range IS NOT NULL",
                params![now],
            )?;
            let ext = tx.execute(
                "UPDATE track_ext
                 SET replaygain_json = NULL
                 WHERE replaygain_json IS NOT NULL",
                [],
            )?;
            (pf, ext)
        };
        let cleared = pf_cleared.max(ext_cleared);
        if cleared > 0 {
            bump_browse_revision_tx(tx, "library", now)?;
        }
        Ok(cleared)
    })
}

/// Candidate row fed into the 5-pass duplicate detection engine, preserving CUE/SACD sub-track
/// identity so multi-track CUE sheets sharing one audio image never false-collide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCandidateRow {
    pub id: String,
    pub file_key: String,
    pub file_path: String,
    pub sub_track: Option<i32>,
    pub cue_start_sec: Option<f64>,
    pub cue_end_sec: Option<f64>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub size: i64,
    pub sample_rate: i64,
    pub bitrate: i64,
    pub format: String,
    pub content_hash: Option<String>,
}

/// Lists all local tracks with physical file size, hash, and CUE/SACD sub-track fields for
/// 5-pass duplicate detection.
pub fn list_duplicate_candidates(db: &TwilightDb) -> DbResult<Vec<DuplicateCandidateRow>> {
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT
                t.id,
                t.file_key,
                COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                COALESCE(t.cue_track_no, t.sacd_iso_track),
                t.cue_start_sec,
                t.cue_end_sec,
                t.title,
                t.artist,
                t.album,
                t.duration,
                COALESCE(f.size, 0),
                COALESCE(t.sample_rate, 0),
                COALESCE(t.bitrate, 0),
                COALESCE(NULLIF(t.codec, ''), f.ext, ''),
                f.content_hash
             FROM tracks t
             LEFT JOIN physical_files f ON f.file_key = t.file_key
             WHERE t.source = 'local'
             ORDER BY t.rowid_seq ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let sub_raw: Option<i64> = r.get(3)?;
                Ok(DuplicateCandidateRow {
                    id: r.get(0)?,
                    file_key: r.get(1)?,
                    file_path: r.get(2)?,
                    sub_track: sub_raw.and_then(|v| i32::try_from(v).ok()),
                    cue_start_sec: r.get(4)?,
                    cue_end_sec: r.get(5)?,
                    title: r.get(6)?,
                    artist: r.get(7)?,
                    album: r.get(8)?,
                    duration: r.get(9)?,
                    size: r.get(10)?,
                    sample_rate: r.get(11)?,
                    bitrate: r.get(12)?,
                    format: r.get(13)?,
                    content_hash: r.get(14)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Persists computed content SHA-256 hashes `(file_key, content_hash)` back to `physical_files`.
pub fn update_physical_file_hashes(
    db: &TwilightDb,
    hashes: &[(String, String)],
) -> DbResult<usize> {
    if hashes.is_empty() {
        return Ok(0);
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        let mut stmt = tx.prepare_cached(
            "UPDATE physical_files
             SET content_hash = ?2, updated_at = ?3
             WHERE file_key = ?1
               AND (content_hash IS NULL OR content_hash <> ?2)",
        )?;
        let mut updated = 0usize;
        for (file_key, hash) in hashes {
            let fk = file_key.trim();
            let h = hash.trim();
            if fk.is_empty() || h.is_empty() {
                continue;
            }
            updated += stmt.execute(params![fk, h, now])?;
        }
        Ok(updated)
    })
}

/// Local track projection scanned by the Library Health analyzer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthTrackRow {
    pub id: String,
    pub file_key: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub cover_ref: Option<String>,
    pub missing_since: Option<i64>,
    pub size: i64,
    pub format: String,
}

/// Active catalog entity projection highlighting missing identity, introduction, or artwork.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthEntityRow {
    pub entity_id: String,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub link_state: Option<String>,
    pub has_confirmed_identity: bool,
    pub has_intro: bool,
    pub has_image: bool,
    pub pending_candidates: usize,
    pub active_jobs: usize,
}

/// Snapshot of local tracks, unhealthy catalog entities, and maintenance counters for Library Health.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHealthRawSnapshot {
    pub tracks: Vec<HealthTrackRow>,
    pub entities: Vec<HealthEntityRow>,
    pub pending_candidate_count: usize,
    pub active_job_count: usize,
    pub exclusion_count: usize,
}

/// Reads a consistent snapshot of local track metadata/missing status, active catalog entity
/// enrichment gaps, pending candidate/job counts, and exclusion count.
pub fn query_library_health_rows(db: &TwilightDb) -> DbResult<LibraryHealthRawSnapshot> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;

        let tracks = {
            let mut stmt = tx.prepare_cached(
                "SELECT
                    t.id,
                    t.file_key,
                    COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                    t.title,
                    t.artist,
                    t.album,
                    t.genre,
                    t.cover_ref,
                    f.missing_since,
                    COALESCE(f.size, 0),
                    COALESCE(NULLIF(t.codec, ''), f.ext, '')
                 FROM tracks t
                 LEFT JOIN physical_files f ON f.file_key = t.file_key
                 WHERE t.source = 'local'
                 ORDER BY t.rowid_seq ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(HealthTrackRow {
                        id: r.get(0)?,
                        file_key: r.get(1)?,
                        file_path: r.get(2)?,
                        title: r.get(3)?,
                        artist: r.get(4)?,
                        album: r.get(5)?,
                        genre: r.get(6)?,
                        cover_ref: r.get(7)?,
                        missing_since: r.get(8)?,
                        size: r.get(9)?,
                        format: r.get(10)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let entities = {
            let mut stmt = tx.prepare_cached(
                "WITH entity_status AS (
                    SELECT
                        e.id AS entity_id,
                        e.kind AS kind,
                        e.title AS title,
                        e.artist AS artist,
                        l.state AS link_state,
                        CASE WHEN l.state = 'confirmed' AND l.target_id IS NOT NULL THEN 1 ELSE 0 END AS has_confirmed_identity,
                        CASE WHEN (
                            EXISTS(
                                SELECT 1 FROM metadata_overrides o
                                WHERE o.entity_id = e.id
                                  AND json_extract(o.payload, '$.mode') = 'value'
                                  AND length(trim(COALESCE(json_extract(o.payload, '$.value'), ''))) > 0
                            ) OR (
                                l.state = 'confirmed' AND l.target_id IS NOT NULL AND EXISTS(
                                    SELECT 1 FROM metadata_facts f
                                    WHERE f.target_id = l.target_id
                                      AND f.field IN ('introduction', 'description')
                                )
                            )
                        ) THEN 1 ELSE 0 END AS has_intro,
                        CASE WHEN (
                            EXISTS(
                                SELECT 1 FROM metadata_artwork_overrides a
                                WHERE a.entity_id = e.id
                                  AND json_extract(a.payload, '$.mode') = 'value'
                            ) OR (
                                l.state = 'confirmed' AND l.target_id IS NOT NULL AND EXISTS(
                                    SELECT 1 FROM metadata_facts f
                                    WHERE f.target_id = l.target_id
                                      AND f.field = 'artwork'
                                )
                            )
                        ) THEN 1 ELSE 0 END AS has_image,
                        (SELECT COUNT(*) FROM metadata_identity_candidates c
                         WHERE c.entity_id = e.id AND c.state = 'candidate') AS pending_candidates,
                        (SELECT COUNT(*) FROM metadata_jobs j
                         WHERE (j.entity_id = e.id OR (l.target_id IS NOT NULL AND j.entity_id = l.target_id))
                           AND j.state IN ('queued', 'running', 'retry_wait', 'retrying', 'waiting_rate_limit')) AS active_jobs
                    FROM catalog_entities e
                    LEFT JOIN metadata_identity_links l ON l.entity_id = e.id AND l.kind = e.kind
                    WHERE e.kind IN ('artist', 'album_project', 'release', 'recording')
                      AND EXISTS(
                          SELECT 1
                          FROM catalog_native_entity_sources b
                          JOIN catalog_sources s ON s.id = b.source_id
                          WHERE b.entity_id = e.id
                            AND s.availability <> 'missing'
                            AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id = s.id)
                            AND (
                                s.provider <> 'local'
                                OR (
                                    EXISTS(SELECT 1 FROM tracks t WHERE t.id = s.track_id)
                                    AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id = s.track_id)
                                )
                            )
                      )
                 )
                 SELECT
                    entity_id,
                    kind,
                    title,
                    artist,
                    link_state,
                    has_confirmed_identity,
                    has_intro,
                    has_image,
                    pending_candidates,
                    active_jobs
                 FROM entity_status
                 WHERE has_confirmed_identity = 0
                    OR (kind IN ('artist', 'album_project') AND (has_intro = 0 OR has_image = 0))
                    OR (kind = 'release' AND has_image = 0)
                 ORDER BY kind ASC, entity_id ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(HealthEntityRow {
                        entity_id: r.get(0)?,
                        kind: r.get(1)?,
                        title: r.get(2)?,
                        artist: r.get(3)?,
                        link_state: r.get(4)?,
                        has_confirmed_identity: r.get::<_, i64>(5)? != 0,
                        has_intro: r.get::<_, i64>(6)? != 0,
                        has_image: r.get::<_, i64>(7)? != 0,
                        pending_candidates: r.get::<_, i64>(8)?.max(0) as usize,
                        active_jobs: r.get::<_, i64>(9)?.max(0) as usize,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let pending_candidate_count: usize = tx
            .query_row(
                "SELECT COUNT(*) FROM metadata_identity_candidates WHERE state = 'candidate'",
                [],
                |r| r.get::<_, i64>(0),
            )?
            .max(0) as usize;
        let active_job_count: usize = tx
            .query_row(
                "SELECT COUNT(*) FROM metadata_jobs
                 WHERE state IN ('queued', 'running', 'retry_wait', 'retrying', 'waiting_rate_limit')",
                [],
                |r| r.get::<_, i64>(0),
            )?
            .max(0) as usize;
        let exclusion_count: usize = tx
            .query_row("SELECT COUNT(*) FROM library_exclusions", [], |r| {
                r.get::<_, i64>(0)
            })?
            .max(0) as usize;

        tx.commit()?;
        Ok(LibraryHealthRawSnapshot {
            tracks,
            entities,
            pending_candidate_count,
            active_job_count,
            exclusion_count,
        })
    })
}

/// Removes missing tracks using the canonical track-removal transaction and prunes any
/// `physical_files` entries left unreferenced by remaining tracks.
pub fn remove_missing_tracks(db: &TwilightDb, track_ids: &[String]) -> DbResult<usize> {
    if track_ids.is_empty() {
        return Ok(0);
    }
    let now = now_epoch_ms();
    db.write(|tx| {
        let mut file_keys = HashSet::new();
        {
            let mut stmt = tx.prepare_cached("SELECT file_key FROM tracks WHERE id = ?1")?;
            for id in track_ids {
                if let Some(fk) = stmt
                    .query_row(params![id], |r| r.get::<_, String>(0))
                    .optional()?
                    && !fk.is_empty()
                {
                    file_keys.insert(fk);
                }
            }
        }
        let deleted = remove_tracks_tx(tx, track_ids, now)?;
        if deleted > 0 && !file_keys.is_empty() {
            let mut del_pf = tx.prepare_cached(
                "DELETE FROM physical_files
                 WHERE file_key = ?1
                   AND NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = ?1)",
            )?;
            for fk in file_keys {
                del_pf.execute(params![fk])?;
            }
        }
        Ok(deleted)
    })
}

/// Lightweight local track metadata summary used by the Batch Audio Tag Writer UI and service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTagTrackSummary {
    pub id: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: Option<i32>,
    pub track_no: Option<i32>,
    pub disc_no: Option<i32>,
    pub format: String,
}

/// Lists local tracks with editable tag fields for batch tag writing.
pub fn list_tracks_for_batch_tags(
    db: &TwilightDb,
    track_ids: Option<&[String]>,
    limit: usize,
) -> DbResult<Vec<BatchTagTrackSummary>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    if let Some(ids) = track_ids
        && ids.is_empty()
    {
        return Ok(Vec::new());
    }
    let capped = limit.min(10_000) as i64;
    let filter_json = track_ids.map(serde_json::to_string).transpose()?;
    db.read(|conn| {
        let map_row = |r: &rusqlite::Row<'_>| {
            let year: Option<i64> = r.get(7)?;
            let track_no: Option<i64> = r.get(8)?;
            let disc_no: Option<i64> = r.get(9)?;
            Ok(BatchTagTrackSummary {
                id: r.get(0)?,
                file_path: r.get(1)?,
                title: r.get(2)?,
                artist: r.get(3)?,
                album: r.get(4)?,
                album_artist: r.get(5)?,
                genre: r.get(6)?,
                year: year.and_then(|v| i32::try_from(v).ok()),
                track_no: track_no.and_then(|v| i32::try_from(v).ok()),
                disc_no: disc_no.and_then(|v| i32::try_from(v).ok()),
                format: r.get(10)?,
            })
        };
        if let Some(ref raw_ids) = filter_json {
            let mut stmt = conn.prepare_cached(
                "SELECT
                    t.id,
                    COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                    t.title,
                    t.artist,
                    t.album,
                    t.album_artist,
                    t.genre,
                    t.year,
                    t.track_number,
                    t.disc_number,
                    COALESCE(NULLIF(t.codec, ''), f.ext, '')
                 FROM tracks t
                 LEFT JOIN physical_files f ON f.file_key = t.file_key
                 WHERE t.source = 'local'
                   AND t.id IN (SELECT value FROM json_each(?1))
                 ORDER BY t.rowid_seq ASC
                 LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![raw_ids, capped], map_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT
                    t.id,
                    COALESCE(NULLIF(f.abs_path, ''), t.portable_path),
                    t.title,
                    t.artist,
                    t.album,
                    t.album_artist,
                    t.genre,
                    t.year,
                    t.track_number,
                    t.disc_number,
                    COALESCE(NULLIF(t.codec, ''), f.ext, '')
                 FROM tracks t
                 LEFT JOIN physical_files f ON f.file_key = t.file_key
                 WHERE t.source = 'local'
                 ORDER BY t.rowid_seq ASC
                 LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![capped], map_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    })
}

/// Fetches the lightweight `track_ext.replaygain_json` blob for `track_id` without
/// bloating virtualized 100k-row `TrackRecord` queries.
pub fn get_track_replaygain_json(db: &TwilightDb, track_id: &str) -> DbResult<Option<String>> {
    let trimmed = track_id.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT replaygain_json FROM track_ext WHERE track_id = ?1 LIMIT 1",
        )?;
        let raw: Option<String> = stmt
            .query_row(params![trimmed], |row| row.get(0))
            .optional()?
            .flatten();
        Ok(raw
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    })
}

#[cfg(test)]
mod genre_cover_tests {
    use super::*;

    #[test]
    fn genre_cover_slots_use_newest_sequence_for_ties_and_keep_empty_images() {
        let db = TwilightDb::open_in_memory().unwrap();
        let rows = [
            ("first", 9, Some("first.jpg")),
            ("no-cover", 9, None),
            ("third", 9, Some("shared.jpg")),
            ("newest", 10, Some("shared.jpg")),
            ("inserted-last", 8, Some("old.jpg")),
        ].map(|(id, added_at, cover)| TrackInput {
            id: id.into(),
            title: id.into(),
            source: "local".into(),
            file_path: format!("C:/genre/{id}.wav"),
            added_at,
            cover_ref: cover.map(str::to_owned),
            ..Default::default()
        });
        upsert_tracks(&db, &rows).unwrap();
        assert_eq!(recent_genre_cover_references(&db, 4).unwrap(), [
            Some("shared.jpg".into()), Some("shared.jpg".into()), None, Some("first.jpg".into()),
        ]);
    }
}

#[cfg(test)]
mod replaygain_json_tests {
    use super::*;

    #[test]
    fn get_track_replaygain_json_reads_seeded_and_absent_rows() {
        let db = TwilightDb::open_in_memory().unwrap();
        assert_eq!(get_track_replaygain_json(&db, "").unwrap(), None);
        assert_eq!(get_track_replaygain_json(&db, "missing-track").unwrap(), None);

        upsert_tracks(
            &db,
            &[TrackInput {
                id: "tr-wf-1".into(),
                source: "local".into(),
                title: "A".into(),
                artist: "Art".into(),
                album: "Alb".into(),
                file_path: "C:/music/a.wav".into(),
                duration: 12.0,
                replaygain_json: Some("{\"waveformPeaks\":\"AAAA\"}".into()),
                ..Default::default()
            }],
        )
        .unwrap();

        assert_eq!(
            get_track_replaygain_json(&db, "tr-wf-1").unwrap().as_deref(),
            Some("{\"waveformPeaks\":\"AAAA\"}")
        );
    }
}
