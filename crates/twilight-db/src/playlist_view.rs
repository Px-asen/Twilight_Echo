//! Ordered playlist occurrences, paged independently of the local-library membership.
use std::{collections::HashSet, ops::Range, sync::Arc};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::library::{
    LIBRARY_MAX_PAGE_SIZE, LibrarySort, SortDirection, TRACK_SELECT_COLS, TrackRecord,
    get_browse_revision_conn, row_to_track_record,
};
use crate::personal::{PlaylistItemRecord, PlaylistRecord};
use crate::queue::QueueInsertItem;
use crate::search::{PreparedSearchFields, query_search_candidate_rowids};
use crate::{DbError, DbResult, TwilightDb};

#[derive(Debug, Clone, Default)]
pub struct PlaylistQuery {
    pub search: String,
    /// None retains the stored playlist order, including repeated tracks.
    pub sort: Option<LibrarySort>,
    pub direction: SortDirection,
}

#[derive(Debug, Clone)]
pub struct PlaylistSnapshot {
    pub playlist: PlaylistRecord,
    pub library_revision: i64,
    pub metadata_revision: i64,
    pub entry_ids: Arc<[String]>,
    pub total_duration: f64,
    pub(crate) manual_resolution: Option<Arc<crate::manual_resolution::ManualResolution>>,
    pub aggregate: Option<Arc<crate::aggregate_view::AggregateView>>,
    pub has_provider_rows:bool,
}

#[derive(Debug, Clone)]
pub struct PlaylistRow {
    pub item: PlaylistItemRecord,
    pub track: Option<TrackRecord>,
}

impl PlaylistRow {
    /// Retain provider/path metadata even when the source is no longer in the library.
    pub fn queue_item(&self) -> DbResult<QueueInsertItem> {
        if let Some(external) = &self.item.external_entry_json {
            let entry: Value = serde_json::from_str(external)?;
            if !matches!(
                entry["resolution"]["state"].as_str(),
                Some("local" | "streaming")
            ) {
                return Err(DbError::invalid_arg("外部歌单条目尚未匹配到可播放音源"));
            }
        }
        let mut snapshot = if let Some(track) = &self.track {
            serde_json::to_value(track)?
        } else {
            self.item
                .snapshot_json
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_else(|| serde_json::json!({}))
        };
        if !snapshot.is_object() {
            return Err(DbError::invalid_arg("歌单歌曲快照不是对象"));
        }
        let id = self.track.as_ref().map_or(&self.item.track_id, |t| &t.id);
        snapshot["id"] = id.clone().into();
        snapshot["source"] = self
            .track
            .as_ref()
            .map_or(self.item.source.as_str(), |t| t.source.as_str())
            .into();
        snapshot["filePath"] = self
            .track
            .as_ref()
            .map_or(self.item.portable_path.as_str(), |t| {
                t.portable_path.as_str()
            })
            .into();
        if self.track.is_none() {
            // Queue hydration must retain the exact snapshot when a library ID has been reused.
            snapshot["playlistSourceSnapshot"] = true.into();
        }
        Ok(QueueInsertItem {
            track_id: id.clone(),
            snapshot_json: Some(serde_json::to_string(&snapshot)?),
        })
    }
}

fn header(conn: &Connection, id: &str) -> DbResult<PlaylistRecord> {
    conn.query_row("SELECT id,name,kind,description,cover_ref,is_favorites_backing,aggregate_rule_json,external_source_path,revision,(SELECT COUNT(*) FROM playlist_items WHERE playlist_id=p.id),updated_at,metadata_json FROM playlists p WHERE id=?1", [id], |r|Ok(PlaylistRecord {
        id:r.get(0)?, name:r.get(1)?, kind:r.get(2)?, description:r.get(3)?, cover_ref:r.get(4)?, is_favorites_backing:r.get(5)?, aggregate_rule_json:r.get(6)?, external_source_path:r.get(7)?, revision:r.get(8)?, item_count:r.get(9)?, updated_at:r.get(10)?,metadata_json:r.get(11)?,
    })).optional()?.ok_or_else(||DbError::NotFound("歌单已被删除".into()))
}

pub fn open_playlist(
    db: &TwilightDb,
    id: &str,
    query: &PlaylistQuery,
) -> DbResult<PlaylistSnapshot> {
    if query.sort.is_some_and(|sort| {
        !matches!(
            sort,
            LibrarySort::Title | LibrarySort::Artist | LibrarySort::Duration
        )
    }) {
        return Err(DbError::invalid_arg("尚不支持此歌单排序"));
    }
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let playlist = header(&tx, id)?;
        let library_revision=get_browse_revision_conn(&tx,"library")?;
        let metadata_revision=get_browse_revision_conn(&tx,"metadata")?;
        let has_provider_rows=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND source NOT IN ('','local','playlist-import'))",[id],|r|r.get::<_,bool>(0))?;
        if matches!(playlist.kind.as_str(),"manual"|"aggregate") && !playlist.is_favorites_backing &&
            serde_json::from_str::<Value>(&playlist.metadata_json)?["groupRecordings"]
                .as_bool().unwrap_or(playlist.kind=="aggregate") {
            let ids=tx.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?.query_map([id],|r|r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
            let mut snapshot=PlaylistSnapshot{playlist,library_revision,metadata_revision,has_provider_rows,manual_resolution:None,aggregate:None,entry_ids:ids.into(),total_duration:0.};
            crate::aggregate_view::project(&tx,&mut snapshot,query)?;tx.commit()?;return Ok(snapshot)
        }
        let search=query.search.trim();
        let candidates=if search.is_empty() {None} else {Some(query_search_candidate_rowids(&tx, search, i64::MAX as usize)?.into_iter().collect::<HashSet<_>>())};
        // Read only the search/sort columns, not every TrackRecord or snapshot payload.
        let mut stmt = tx.prepare("SELECT i.entry_id,COALESCE(t.title,json_extract(i.snapshot_json,'$.title'),''),COALESCE(t.artist,json_extract(i.snapshot_json,'$.artist'),''),COALESCE(t.album,json_extract(i.snapshot_json,'$.album'),''),COALESCE(t.duration,json_extract(i.snapshot_json,'$.duration'),0),i.portable_path,t.rowid_seq FROM playlist_items i LEFT JOIN tracks t ON t.id=i.track_id AND t.source=i.source AND (i.portable_path='' OR t.portable_path=i.portable_path) AND i.external_entry_json IS NULL AND json_extract(i.snapshot_json,'$.cueRange') IS NULL AND json_extract(i.snapshot_json,'$.subTrack') IS NULL WHERE i.playlist_id=?1 ORDER BY i.position")?;
        let mut rows = stmt.query([id])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let artist: String = row.get(2)?;
            let album: String = row.get(3)?;
            let duration: f64 = row.get(4)?;
            let path: String = row.get(5)?;
            if let Some(candidates)=&candidates {
                let rowid:Option<i64>=row.get(6)?;
                let matches=if let Some(rowid)=rowid {candidates.contains(&rowid)} else {
                    let name=path.rsplit(['/', '\\']).next().unwrap_or_default();
                    let fields=PreparedSearchFields::from_metadata(&title,&artist,&album,name,None,None,None,0,false);
                    let text=format!("{title} {artist} {album} {name} {} {} {}",fields.title_initials,fields.artist_initials,fields.album_initials).to_lowercase();
                    search.split_whitespace().all(|term|text.contains(&term.to_lowercase()))
                };
                if !matches {continue;}
            }
            let key = match query.sort {
                Some(LibrarySort::Title) => crate::pinyin::build_zh_sort_key(&title),
                Some(LibrarySort::Artist) => crate::pinyin::build_zh_sort_key(&format!("{artist}\0{album}\0{title}")),
                _ => Vec::new(),
            };
            entries.push((id, key, duration));
        }
        drop(rows); drop(stmt);
        if let Some(sort) = query.sort {
            entries.sort_by(|a,b| {
                let order = match sort {
                    LibrarySort::Duration => a.2.total_cmp(&b.2),
                    _ => a.1.cmp(&b.1),
                };
                if query.direction == SortDirection::Desc { order.reverse() } else { order }
            });
        }
        let total_duration = entries.iter().map(|e|e.2).sum();
        let entry_ids = entries.into_iter().map(|e|e.0).collect::<Vec<_>>().into();
        tx.commit()?;
        Ok(PlaylistSnapshot { playlist, library_revision, metadata_revision, entry_ids, total_duration,manual_resolution:None,aggregate:None,has_provider_rows })
    })
}

pub(crate) fn validate_snapshot(conn: &Connection, view: &PlaylistSnapshot) -> DbResult<()> {
    if let Some(group)=&view.aggregate && crate::music_search::read_versions(conn)?.0!=group.version{return Err(DbError::invalid_arg("歌曲版本已变化，请重新打开歌单"));}
    if let Some(r)=&view.manual_resolution { let actual=crate::music_search::read_versions(conn)?.0; if r.stamp!=actual {return Err(DbError::StaleRevision{expected:r.stamp.revision,actual:actual.revision})} }
    let revision: Option<i64> = conn
        .query_row(
            "SELECT revision FROM playlists WHERE id=?1",
            [&view.playlist.id],
            |r| r.get(0),
        )
        .optional()?;
    let actual = revision.ok_or_else(|| DbError::NotFound("歌单已被删除".into()))?;
    for (expected, actual) in [
        (view.playlist.revision, actual),
        (
            view.library_revision,
            get_browse_revision_conn(conn, "library")?,
        ),
        (
            view.metadata_revision,
            get_browse_revision_conn(conn, "metadata")?,
        ),
    ] {
        if expected != actual {
            return Err(DbError::StaleRevision { expected, actual });
        }
    }
    Ok(())
}

pub(crate) fn read_rows_conn(
    conn: &Connection,
    view: &PlaylistSnapshot,
    range: Range<usize>,
) -> DbResult<Vec<(usize, PlaylistRow)>> {
    Ok(read_rows_batch(conn, view, range, false)?
        .into_iter()
        .map(|(index, row, _)| (index, row))
        .collect())
}

fn read_rows_batch(
    conn: &Connection,
    view: &PlaylistSnapshot,
    range: Range<usize>,
    with_payload: bool,
) -> DbResult<Vec<(usize, PlaylistRow, Option<String>)>> {
    let end = range.end.min(view.entry_ids.len());
    if range.start >= end {
        return Ok(Vec::new());
    }
    let entry_ids = &view.entry_ids[range.start..end];
    let (requested, entry_id, replacement) = match &view.manual_resolution {
        Some(resolution) if !resolution.replacements.is_empty() => {
            // The manual resolution only replaces detached IDs. Keep the saved item intact.
            let entries = entry_ids
                .iter()
                .map(|id| (id, resolution.replacements.get(id)))
                .collect::<Vec<_>>();
            (
                serde_json::to_string(&entries)?,
                "json_extract(page.value, '$[0]')",
                "json_extract(page.value, '$[1]')",
            )
        }
        _ => (serde_json::to_string(entry_ids)?, "page.value", "NULL"),
    };
    let (payload, payload_join) = if with_payload {
        (
            ", e.source_payload_json AS playlist_source_payload",
            "LEFT JOIN track_ext e ON e.track_id=t.id",
        )
    } else {
        ("", "")
    };
    let sql = format!(
        "{TRACK_SELECT_COLS}, i.playlist_id, i.position, i.entry_id,
            i.track_id AS playlist_track_id, i.source AS playlist_source,
            i.portable_path AS playlist_path, i.portable_path_rev, i.snapshot_json,
            i.added_at AS playlist_added_at, i.external_entry_json, page.key AS page_index,
            {replacement} IS NOT NULL AS playlist_has_replacement {payload}
         FROM json_each(?2) page
         LEFT JOIN playlist_items i ON i.playlist_id=?1 AND i.entry_id={entry_id}
         LEFT JOIN tracks t ON t.id=COALESCE({replacement}, i.track_id)
         {payload_join}"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params![view.playlist.id, requested])?;
    let mut result = Vec::with_capacity(end - range.start);
    while let Some(row) = rows.next()? {
        let item = PlaylistItemRecord {
            playlist_id: row
                .get::<_, Option<String>>("playlist_id")?
                .ok_or_else(|| DbError::NotFound("歌单条目已变化，请刷新后重试".into()))?,
            position: row.get("position")?,
            entry_id: row.get("entry_id")?,
            track_id: row.get("playlist_track_id")?,
            source: row.get("playlist_source")?,
            portable_path: row.get("playlist_path")?,
            portable_path_rev: row.get("portable_path_rev")?,
            snapshot_json: row.get("snapshot_json")?,
            added_at: row.get("playlist_added_at")?,
            external_entry_json: row.get("external_entry_json")?,
        };
        let track = if row.get::<_, Option<i64>>(0)?.is_some() {
            let candidate = row_to_track_record(row)?;
            if row.get::<_, bool>("playlist_has_replacement")?
                || live_track_matches_item(&candidate, &item)?
            {
                Some(candidate)
            } else {
                None
            }
        } else {
            None
        };
        let payload = if with_payload && track.is_some() {
            row.get("playlist_source_payload")?
        } else {
            None
        };
        let index = range.start + row.get::<_, usize>("page_index")?;
        result.push((index, PlaylistRow { item, track }, payload));
    }
    // Order by the snapshot's occurrence indices without buffering large payloads in a SQL sorter.
    result.sort_unstable_by_key(|(index, _, _)| *index);
    Ok(result)
}

fn live_track_matches_item(track: &TrackRecord, item: &PlaylistItemRecord) -> DbResult<bool> {
    // Stored source identity survives a reused library ID or a removed provider.
    if track.source != item.source
        || (!item.portable_path.is_empty() && track.portable_path != item.portable_path)
        || item.external_entry_json.is_some()
    {
        return Ok(false);
    }
    let snapshot = item
        .snapshot_json
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()?;
    Ok(!snapshot.is_some_and(|snapshot| {
        snapshot.get("cueRange").is_some_and(|v| !v.is_null())
            || snapshot.get("subTrack").is_some_and(|v| !v.is_null())
    }))
}

pub fn read_playlist_rows(
    db: &TwilightDb,
    view: &PlaylistSnapshot,
    range: Range<usize>,
) -> DbResult<Vec<(usize, PlaylistRow)>> {
    read_playlist_page(db, view, range, read_rows_conn)
}

/// Reads the visible rows and each live track's source payload in the same snapshot.
/// The payload is absent for snapshot-only occurrences and tracks without extensions.
pub fn read_playlist_rows_with_payload(
    db: &TwilightDb,
    view: &PlaylistSnapshot,
    range: Range<usize>,
) -> DbResult<Vec<(usize, PlaylistRow, Option<String>)>> {
    read_playlist_page(db, view, range, |conn, view, range| {
        read_rows_batch(conn, view, range, true)
    })
}

fn read_playlist_page<T: Send>(
    db: &TwilightDb,
    view: &PlaylistSnapshot,
    range: Range<usize>,
    read_page: fn(&Connection, &PlaylistSnapshot, Range<usize>) -> DbResult<Vec<T>>,
) -> DbResult<Vec<T>> {
    if range.len() > LIBRARY_MAX_PAGE_SIZE {
        return Err(DbError::invalid_arg("歌单单次读取不能超过 1000 首"));
    }
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        validate_snapshot(&tx, view)?;
        let rows = read_page(&tx, view, range)?;
        tx.commit()?;
        Ok(rows)
    })
}

/// Resolve the clicked occurrence and its selection in a single consistent read.
pub fn context_rows(
    db: &TwilightDb,
    view: &PlaylistSnapshot,
    index: usize,
    ranges: &[(usize, usize)],
) -> DbResult<(Vec<PlaylistRow>, bool)> {
    if index >= view.entry_ids.len() {
        return Err(DbError::invalid_arg("歌曲已不在当前歌单中"));
    }
    let selected = ranges
        .iter()
        .any(|&(start, end)| start <= index && index < end);
    let mut ranges = if selected {
        ranges.to_vec()
    } else {
        vec![(index, index + 1)]
    };
    ranges.sort_unstable();
    if ranges.len() > crate::library::SELECTION_MAX_RANGES
        || ranges
            .iter()
            .any(|&(start, end)| start >= end || end > view.entry_ids.len())
    {
        return Err(DbError::invalid_arg("歌单选择范围已失效"));
    }
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        validate_snapshot(&tx, view)?;
        let mut result = Vec::new();
        let mut consumed = 0;
        for (start, end) in ranges {
            let start = start.max(consumed);
            for offset in (start..end).step_by(200) {
                result.extend(
                    read_rows_conn(&tx, view, offset..(offset + 200).min(end))?
                        .into_iter()
                        .map(|(_, row)| row),
                );
            }
            consumed = consumed.max(end);
        }
        tx.commit()?;
        Ok((result, selected))
    })
}

pub(crate) fn queue_items_conn(
    conn: &Connection,
    view: &PlaylistSnapshot,
) -> DbResult<Vec<QueueInsertItem>> {
    validate_snapshot(conn, view)?;
    let mut items = Vec::with_capacity(view.entry_ids.len());
    for start in (0..view.entry_ids.len()).step_by(200) {
        for (_, row) in read_rows_conn(conn, view, start..start + 200)? {
            items.push(row.queue_item()?);
        }
    }
    Ok(items)
}

/// Snapshot-only entries remain visible; callers can distinguish these from live library rows.
pub fn snapshot_metadata(row: &PlaylistRow) -> DbResult<Value> {
    row.item
        .snapshot_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map(|v| v.unwrap_or_else(|| serde_json::json!({})))
        .map_err(DbError::from)
}
