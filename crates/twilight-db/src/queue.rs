//! SQLite-owned 100k+ playback queues, shuffle permutation, 20-step undo history,
//! reference-counted garbage collection, and 2-slot [`LibraryNativeQueueMaintainer`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rand::seq::SliceRandom;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::library::{LIBRARY_MAX_PAGE_SIZE, TrackRecord, now_epoch_ms};
use crate::pool::TwilightDb;

/// Maximum retained undo steps per queue matching `MAX_QUEUE_HISTORY = 20`.
pub const MAX_QUEUE_HISTORY: usize = 20;
/// Maximum batch size for queue removal edits (`1000`).
pub const MAX_QUEUE_REMOVE_BATCH: usize = 1000;
/// Default unreferenced queue retention before GC (`1 hour`).
pub const DEFAULT_QUEUE_GC_AGE_MS: i64 = 60 * 60 * 1000;

/// Queue ordering mode (`original` vs `shuffle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueOrder {
    /// Original insertion / source order (`original_position`).
    #[default]
    Original,
    /// Shuffled permutation (`position`), keeping `selected_entry` pinned first on shuffle start.
    Shuffle,
}

impl QueueOrder {
    fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Shuffle => "shuffle",
        }
    }

    fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("shuffle") {
            Self::Shuffle
        } else {
            Self::Original
        }
    }
}

/// Playback repeat/shuffle mode bound to a queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueuePlayMode {
    /// Play sequentially and stop after the last entry.
    #[default]
    Sequential,
    /// Loop entire queue.
    Loop,
    /// Repeat active track indefinitely.
    RepeatOne,
    /// Shuffle queue order and loop.
    Shuffle,
}

impl QueuePlayMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sequential => "sequential",
            Self::Loop => "loop",
            Self::RepeatOne => "repeat_one",
            Self::Shuffle => "shuffle",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "sequential" => Some(Self::Sequential),
            "loop" => Some(Self::Loop),
            "repeat_one" => Some(Self::RepeatOne),
            "shuffle" => Some(Self::Shuffle),
            _ => None,
        }
    }
}

/// Item descriptor inserted into a library queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueInsertItem {
    /// Track ID (`tracks.id` when library-backed, or virtual/stream track ID when `snapshot_json` is set).
    pub track_id: String,
    /// Optional serialized JSON snapshot for transient/stream items missing from `tracks`.
    pub snapshot_json: Option<String>,
}

/// Metadata snapshot of a queue stored in `queues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQueueSnapshot {
    /// Queue identifier.
    pub id: String,
    /// Queue lifecycle state (`ready`, `building`, `abandoned`).
    pub state: String,
    /// Active ordering (`original` or `shuffle`).
    pub ordering: QueueOrder,
    /// Bound playback mode, if any.
    pub play_mode: Option<QueuePlayMode>,
    /// Currently selected `entry_id`, if any.
    pub selected_entry_id: Option<String>,
    /// 0-based active index along `position`, or `-1` when nothing is selected.
    pub index: i64,
    /// Total entries in queue.
    pub total: usize,
    /// Optimistic CAS revision counter.
    pub revision: i64,
    /// Whether a structural history entry matches this exact revision.
    #[serde(default)]
    pub can_undo: bool,
    /// Original operation label for the available undo step.
    #[serde(default)]
    pub undo_label: Option<String>,
    /// Queue origin tag (`library`, `playlist`, `manual`, `legacy`).
    pub source_kind: String,
}

/// Hydrated entry inside a queue page or 2-slot playback window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntryView {
    /// Unique occurrence ID (`entry_id`).
    pub entry_id: String,
    /// 0-based active playback position.
    pub position: usize,
    /// 0-based pre-shuffle position.
    pub original_position: usize,
    /// Track identifier.
    pub track_id: String,
    /// Embedded JSON snapshot (for remote/transient entries), if stored.
    pub snapshot_json: Option<String>,
    /// Linked library [`TrackRecord`] when present in `tracks`.
    pub track: Option<TrackRecord>,
}

/// Paged slice of queue entries.
#[derive(Debug, Clone)]
pub struct LibraryQueuePage {
    /// Owning queue snapshot.
    pub queue: LibraryQueueSnapshot,
    /// 0-based page offset.
    pub offset: usize,
    /// Entries in `[offset, offset + limit)`.
    pub items: Vec<QueueEntryView>,
}

/// Gapless playback lookahead window (`<= 2` items: active + optional next).
#[derive(Debug, Clone)]
pub struct QueuePlaybackWindow {
    /// Current queue metadata.
    pub queue: LibraryQueueSnapshot,
    /// Currently selected entry.
    pub current: Option<QueueEntryView>,
    /// Immediately following lookahead entry respecting `play_mode` (none, loop wrap, or repeat-one).
    pub next: Option<QueueEntryView>,
}

/// Mutation commands accepted by [`edit_library_queue`].
#[derive(Debug, Clone)]
pub enum LibraryQueueEdit {
    /// Selects a specific occurrence `entry_id`.
    Select {
        /// Occurrence ID to select.
        entry_id: String,
    },
    /// Moves selection forward (`+1`) or backward (`-1`).
    Step {
        /// `+1` for next, `-1` for previous.
        direction: i32,
        /// Whether to wrap past the queue boundaries.
        wrap: bool,
    },
    /// Inserts items at queue tail or relative to `before_entry_id` / `after_entry_id`.
    Insert {
        /// Items to insert.
        items: Vec<QueueInsertItem>,
        /// Insert immediately before this `entry_id`.
        before_entry_id: Option<String>,
        /// Insert immediately after this `entry_id`.
        after_entry_id: Option<String>,
        /// Deduplicate against existing queue `track_id`s when `false` and `is_extension = true`.
        preserve_duplicates: bool,
        /// Marks incremental paged tail extension (shuffles newly appended tail when queue is shuffled).
        is_extension: bool,
    },
    /// Removes up to 1,000 occurrences from the queue (undoable).
    Remove {
        /// Occurrence IDs to remove.
        entry_ids: Vec<String>,
    },
    /// Moves one occurrence before `before_entry_id` (or to tail when `None`) in both orders.
    Move {
        /// Occurrence ID to move.
        entry_id: String,
        /// Target anchor occurrence ID (`None` = move to end).
        before_entry_id: Option<String>,
    },
    /// Switches playback mode and/or queue ordering (`original` <-> `shuffle`, undoable).
    Mode {
        /// New play mode (`Some` updates `play_mode`; `None` updates ordering only).
        play_mode: Option<QueuePlayMode>,
        /// Target ordering (`Original` or `Shuffle`).
        order: QueueOrder,
    },
    /// Removes all entries from the queue (undoable).
    Clear,
    /// Reverts the latest structural edit (`insert`, `remove`, `move`, `order`, `clear`).
    Undo,
}

/// Result returned by [`edit_library_queue`].
#[derive(Debug, Clone)]
pub struct LibraryQueueEditResult {
    /// Updated queue snapshot.
    pub queue: LibraryQueueSnapshot,
    /// `true` when `Step` reached the boundary with `wrap = false`.
    pub reached_end: bool,
}

#[path="queue_file_open.rs"]mod file_open;pub use file_open::commit_file_open;

/// Creates a new queue populated with `items` (preserving or shuffling initial order).
pub fn create_library_queue(
    db: &TwilightDb,
    queue_id: Option<&str>,
    items: &[QueueInsertItem],
    order: QueueOrder,
    play_mode: Option<QueuePlayMode>,
    selected_index: Option<usize>,
    source_kind: &str,
    source_meta_json: Option<&str>,
) -> DbResult<LibraryQueueSnapshot> {
    create_library_queue_fenced(
        db,
        queue_id,
        items,
        order,
        play_mode,
        selected_index,
        source_kind,
        source_meta_json,
        &[],
    )
}

/// Create a queue only if the captured library identities still match in this transaction.
pub fn create_library_queue_fenced(
    db: &TwilightDb,
    queue_id: Option<&str>,
    items: &[QueueInsertItem],
    order: QueueOrder,
    play_mode: Option<QueuePlayMode>,
    selected_index: Option<usize>,
    source_kind: &str,
    source_meta_json: Option<&str>,
    tracks: &[TrackRecord],
) -> DbResult<LibraryQueueSnapshot> {
    db.write(|tx| {
        crate::library::validate_track_fences(tx, tracks)?;
        create_queue_tx(
            tx,
            queue_id,
            items,
            order,
            play_mode,
            selected_index,
            source_kind,
            source_meta_json,
        )
    })
}

/// Membership/revision validation and queue creation share one write transaction.
pub fn create_playlist_queue(
    db: &TwilightDb,
    view: &crate::playlist_view::PlaylistSnapshot,
    order: QueueOrder,
    play_mode: QueuePlayMode,
    selected_index: usize,
) -> DbResult<LibraryQueueSnapshot> {
    if selected_index >= view.entry_ids.len() {
        return Err(DbError::invalid_arg("当前歌单没有可播放歌曲"));
    }
    db.write(|tx| {
        let items = crate::playlist_view::queue_items_conn(tx, view)?;
        let meta =
            serde_json::json!({"playlistId": view.playlist.id, "revision": view.playlist.revision})
                .to_string();
        create_queue_tx(
            tx,
            None,
            &items,
            order,
            Some(play_mode),
            Some(selected_index),
            "playlist",
            Some(&meta),
        )
    })
}

pub(crate) fn create_queue_tx(
    tx: &Transaction<'_>,
    queue_id: Option<&str>,
    items: &[QueueInsertItem],
    order: QueueOrder,
    play_mode: Option<QueuePlayMode>,
    selected_index: Option<usize>,
    source_kind: &str,
    source_meta_json: Option<&str>,
) -> DbResult<LibraryQueueSnapshot> {
    create_queue_from_rows(tx,queue_id,items.len(),order,play_mode,selected_index,source_kind,source_meta_json,None,|i|Ok(items[i].clone()))
}

/// Restore portable occurrence identities without substituting track IDs for repeated entries.
pub(crate) fn restore_queue_tx(tx:&Transaction<'_>,items:&[QueueInsertItem],ids:&[String],mode:QueuePlayMode,selected:usize)->DbResult<LibraryQueueSnapshot>{
    let mut seen=std::collections::BTreeSet::new();
    if ids.len()!=items.len()||ids.iter().any(|id|id.is_empty()||id.encode_utf16().count()>256||id.contains('\0')||!seen.insert(id)){return Err(DbError::invalid_arg("备份播放队列出现无效或重复的条目标识"))}
    create_queue_from_rows(tx,None,items.len(),QueueOrder::Original,Some(mode),Some(selected),"personal-restore",None,Some(ids),|i|Ok(items[i].clone()))
}

/// Import a prepared provider list atomically without copying every track snapshot into RAM.
/// Rows arrive in original order even for a shuffled queue; only the position map is resident.
pub fn create_prepared_playlist_queue(db:&TwilightDb,view:&crate::playlist_view::PlaylistSnapshot,total:usize,selected:usize,order:QueueOrder,mode:QueuePlayMode,read:impl FnMut(usize)->DbResult<QueueInsertItem>+Send)->DbResult<LibraryQueueSnapshot>{
    if selected>=total{return Err(DbError::invalid_arg("当前歌单没有可播放歌曲"))}
    db.write(|tx|{crate::playlist_view::validate_snapshot(tx,view)?;
        let meta=serde_json::json!({"playlistId":view.playlist.id,"revision":view.playlist.revision}).to_string();
        create_queue_from_rows(tx,None,total,order,Some(mode),Some(selected),"playlist",Some(&meta),None,read)})
}
pub fn create_browse_queue(db:&TwilightDb,total:usize,selected:usize,order:QueueOrder,meta:&str,read:impl FnMut(usize)->DbResult<QueueInsertItem>+Send)->DbResult<LibraryQueueSnapshot>{
    let mode=if order==QueueOrder::Shuffle{QueuePlayMode::Shuffle}else{QueuePlayMode::Sequential};
    create_browse_queue_with_mode(db,total,selected,order,mode,meta,read)
}

/// Keep the selected occurrence and loop policy independent of queue ordering.
pub fn create_browse_queue_with_mode(db:&TwilightDb,total:usize,selected:usize,order:QueueOrder,mode:QueuePlayMode,meta:&str,read:impl FnMut(usize)->DbResult<QueueInsertItem>+Send)->DbResult<LibraryQueueSnapshot>{
    if selected>=total{return Err(crate::DbError::invalid_arg("所选曲目已不在浏览列表中"))}
    db.write(|tx|create_queue_from_rows(tx,None,total,order,Some(mode),Some(selected),"streaming",Some(meta),None,read))
}
/// A local recent list is a library query. Validate its source identities and order at the point
/// where a candidate queue is committed, including when staging took several pages.
pub fn create_recent_query_queue(db:&TwilightDb,total:usize,selected:usize,order:QueueOrder,mode:QueuePlayMode,revision:[i64;2],meta:&str,read:impl FnMut(usize)->DbResult<QueueInsertItem>+Send)->DbResult<LibraryQueueSnapshot>{
    if selected>=total{return Err(DbError::invalid_arg("所选曲目已不在最近播放中"))}
    db.write(|tx|{
        for (scope,expected) in [("albumHistory",revision[0]),("library",revision[1])] {
            let actual=crate::library::get_browse_revision_conn(tx,scope)?;
            if actual!=expected{return Err(DbError::StaleRevision{expected,actual})}
        }
        create_queue_from_rows(tx,None,total,order,Some(mode),Some(selected),"library",Some(meta),None,read)
    })
}
fn create_queue_from_rows(tx:&Transaction<'_>,queue_id:Option<&str>,len:usize,order:QueueOrder,play_mode:Option<QueuePlayMode>,selected:Option<usize>,source_kind:&str,meta:Option<&str>,entry_ids:Option<&[String]>,mut read:impl FnMut(usize)->DbResult<QueueInsertItem>)->DbResult<LibraryQueueSnapshot>{
    let qid=queue_id.map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).unwrap_or_else(||Uuid::new_v4().to_string());
    let now=now_epoch_ms();tx.execute("DELETE FROM queues WHERE id=?1",[&qid])?;
    let selected=selected.filter(|i|*i<len);
    let positions=if order==QueueOrder::Shuffle && len>1{
        let mut original=(0..len).collect::<Vec<_>>();let mut rng=rand::rng();
        if let Some(i)=selected{original.swap(0,i);original[1..].shuffle(&mut rng)}else{original.shuffle(&mut rng)}
        let mut positions=vec![0;len];for(p,i)in original.into_iter().enumerate(){positions[i]=p} Some(positions)
    }else{None};
    tx.execute("INSERT INTO queues(id,state,ordering,play_mode,total_count,revision,source_kind,source_meta_json,created_at,updated_at) VALUES(?1,'ready',?2,?3,?4,1,?5,?6,?7,?7)",params![qid,order.as_str(),play_mode.map(QueuePlayMode::as_str),len as i64,source_kind,meta.unwrap_or("{}"),now])?;
    let mut row=tx.prepare_cached("INSERT INTO queue_entries(queue_id,position,original_position,entry_id,track_id) VALUES(?1,?2,?3,?4,?5)")?;
    let mut snap=tx.prepare_cached("INSERT INTO queue_snapshots(queue_id,entry_id,payload_json) VALUES(?1,?2,?3)")?;
    let mut current=None;
    for i in 0..len{
        let item=read(i)?;let pos=positions.as_ref().map_or(i,|p|p[i]);let id=entry_ids.map_or_else(||Uuid::new_v4().to_string(),|v|v[i].clone());
        row.execute(params![qid,pos as i64,i as i64,id,item.track_id])?;
        if let Some(s)=item.snapshot_json{snap.execute(params![qid,id,s])?;}
        if selected.map_or(pos==0,|v|i==v){current=Some(id);}
    }
    drop(row);drop(snap);
    if let Some(current)=current{tx.execute("UPDATE queues SET selected_entry=?1 WHERE id=?2",params![current,qid])?;}
    get_queue_snapshot_conn(tx,&qid)
}

struct PreparedEntry {
    entry_id: String,
    track_id: String,
    snapshot_json: Option<String>,
}


/// Clones an existing queue (its entries and snapshots) into a new independent queue ID.
pub fn clone_library_queue(
    db: &TwilightDb,
    source_queue_id: &str,
    new_queue_id: Option<&str>,
) -> DbResult<LibraryQueueSnapshot> {
    let target_id = new_queue_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let now = now_epoch_ms();
    db.write(|tx| {
        let src = get_queue_snapshot_conn(tx, source_queue_id)?;
        tx.execute("DELETE FROM queues WHERE id = ?1", params![target_id])?;
        tx.execute(
            "INSERT INTO queues(id, state, ordering, play_mode, selected_entry, total_count, revision, source_kind, source_meta_json, created_at, updated_at)
             SELECT ?1, 'ready', ordering, play_mode, selected_entry, total_count, 1, source_kind, source_meta_json, ?2, ?2
             FROM queues WHERE id = ?3",
            params![target_id, now, src.id],
        )?;
        tx.execute(
            "INSERT INTO queue_entries(queue_id, position, original_position, entry_id, track_id)
             SELECT ?1, position, original_position, entry_id, track_id
             FROM queue_entries WHERE queue_id = ?2",
            params![target_id, src.id],
        )?;
        tx.execute(
            "INSERT INTO queue_snapshots(queue_id, entry_id, payload_json)
             SELECT ?1, entry_id, payload_json
             FROM queue_snapshots WHERE queue_id = ?2",
            params![target_id, src.id],
        )?;
        get_queue_snapshot_conn(tx, &target_id)
    })
}

/// Reads metadata for `queue_id`.
pub fn get_queue_snapshot(db: &TwilightDb, queue_id: &str) -> DbResult<LibraryQueueSnapshot> {
    db.read(|conn| get_queue_snapshot_conn(conn, queue_id))
}

pub(crate) fn get_queue_snapshot_conn(
    conn: &Connection,
    queue_id: &str,
) -> DbResult<LibraryQueueSnapshot> {
    let row: Option<(String, String, String, Option<String>, Option<String>, i64, i64, String)> =
        conn.query_row(
            "SELECT id, state, ordering, play_mode, selected_entry, total_count, revision, source_kind
             FROM queues WHERE id = ?1",
            params![queue_id],
            |r| {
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
            },
        )
        .optional()?;
    let Some((id, state, ordering, play_mode, selected_entry, total_count, revision, source_kind)) =
        row
    else {
        return Err(DbError::NotFound(format!("queue {queue_id}")));
    };

    let index = match selected_entry.as_deref() {
        Some(eid) => conn
            .query_row(
                "SELECT position FROM queue_entries WHERE queue_id = ?1 AND entry_id = ?2",
                params![id, eid],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(-1),
        None => -1,
    };

    let undo_kind: Option<String> = conn.query_row(
        "SELECT kind FROM queue_history WHERE queue_id=?1 AND revision=?2 ORDER BY id DESC LIMIT 1",
        params![id, revision], |row| row.get(0),
    ).optional()?;
    let undo_label = undo_kind
        .as_deref()
        .and_then(|kind| match kind {
            "insert" => Some("添加歌曲"),
            "remove" => Some("移除歌曲"),
            "clear" => Some("清空队列"),
            "move" => Some("移动歌曲"),
            "order" => Some("更改顺序"),
            _ => None,
        })
        .map(str::to_string);
    Ok(LibraryQueueSnapshot {
        id,
        state,
        ordering: QueueOrder::parse(&ordering),
        play_mode: play_mode.as_deref().and_then(QueuePlayMode::parse),
        selected_entry_id: selected_entry,
        index,
        total: total_count.max(0) as usize,
        revision,
        can_undo: undo_kind.is_some(),
        undo_label,
        source_kind,
    })
}

/// Hydrates a paginated slice `[offset, offset + limit)` of a queue directly from SQLite.
pub fn read_queue_page(
    db: &TwilightDb,
    queue_id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<LibraryQueuePage> {
    let capped = limit.clamp(1, LIBRARY_MAX_PAGE_SIZE);
    db.read(|conn| {
        let queue = get_queue_snapshot_conn(conn, queue_id)?;
        let items = load_queue_entries_range(conn, &queue.id, offset, capped)?;
        Ok(LibraryQueuePage {
            queue,
            offset,
            items,
        })
    })
}

/// Returns the gapless 2-slot playback window (`current` + lookahead `next`) for `queue_id`.
pub fn get_queue_playback_window(db: &TwilightDb, queue_id: &str) -> DbResult<QueuePlaybackWindow> {
    db.read(|conn| {
        let queue = get_queue_snapshot_conn(conn, queue_id)?;
        if queue.total == 0 || queue.index < 0 {
            return Ok(QueuePlaybackWindow {
                queue,
                current: None,
                next: None,
            });
        }
        let pos = queue.index as usize;
        let current = load_queue_entries_range(conn, &queue.id, pos, 1)?
            .into_iter()
            .next();
        let next_pos = match queue.play_mode.unwrap_or(QueuePlayMode::Sequential) {
            QueuePlayMode::RepeatOne => Some(pos),
            QueuePlayMode::Loop | QueuePlayMode::Shuffle => {
                if queue.total == 0 {
                    None
                } else if pos + 1 < queue.total {
                    Some(pos + 1)
                } else {
                    Some(0)
                }
            }
            QueuePlayMode::Sequential => {
                if pos + 1 < queue.total {
                    Some(pos + 1)
                } else {
                    None
                }
            }
        };
        let next = match next_pos {
            Some(np) if np == pos => current.clone(),
            Some(np) => load_queue_entries_range(conn, &queue.id, np, 1)?
                .into_iter()
                .next(),
            None => None,
        };
        Ok(QueuePlaybackWindow {
            queue,
            current,
            next,
        })
    })
}

pub(crate) fn load_queue_entries_range(
    conn: &Connection,
    queue_id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<Vec<QueueEntryView>> {
    let mut stmt = conn.prepare_cached(
        "SELECT q.entry_id, q.position, q.original_position, q.track_id, s.payload_json, t.rowid_seq
         FROM queue_entries q
         LEFT JOIN queue_snapshots s ON s.queue_id = q.queue_id AND s.entry_id = q.entry_id
         LEFT JOIN tracks t ON t.id = q.track_id AND COALESCE(json_extract(s.payload_json,'$.playlistSourceSnapshot'),0) != 1
         WHERE q.queue_id = ?1 AND q.position >= ?2
         ORDER BY q.position ASC
         LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![queue_id, offset as i64, limit as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<i64>>(5)?,
        ))
    })?;

    let mut raw_entries = Vec::new();
    let mut rowids = Vec::new();
    for row in rows {
        let item = row?;
        if let Some(rid) = item.5 {
            rowids.push(rid);
        }
        raw_entries.push(item);
    }

    let tracks = crate::library::hydrate_rowids_in_order(conn, &rowids)?;
    let by_rowid: HashMap<i64, TrackRecord> =
        tracks.into_iter().map(|t| (t.rowid_seq, t)).collect();

    Ok(raw_entries
        .into_iter()
        .map(
            |(entry_id, position, original_position, track_id, snapshot_json, rid)| {
                let track = rid.and_then(|r| by_rowid.get(&r).cloned());
                QueueEntryView {
                    entry_id,
                    position: position.max(0) as usize,
                    original_position: original_position.max(0) as usize,
                    track_id,
                    snapshot_json,
                    track,
                }
            },
        )
        .collect())
}

/// Applies an atomic CAS queue mutation (`Select`, `Step`, `Insert`, `Remove`, `Move`, `Mode`,
/// `Clear`, or `Undo`).
pub fn edit_library_queue(
    db: &TwilightDb,
    queue_id: &str,
    expected_revision: i64,
    edit: LibraryQueueEdit,
) -> DbResult<LibraryQueueEditResult> {
    edit_library_queue_fenced(db, queue_id, expected_revision, edit, &[])
}

/// Apply queue revision and library identity guards atomically with the queue edit.
pub fn edit_library_queue_fenced(
    db: &TwilightDb,
    queue_id: &str,
    expected_revision: i64,
    edit: LibraryQueueEdit,
    tracks: &[TrackRecord],
) -> DbResult<LibraryQueueEditResult> {
    edit_library_queue_guarded(db, queue_id, expected_revision, edit, tracks, |_| Ok(()))
}

pub(crate) fn edit_library_queue_guarded(
    db: &TwilightDb,
    queue_id: &str,
    expected_revision: i64,
    edit: LibraryQueueEdit,
    tracks: &[TrackRecord],
    guard: impl FnOnce(&Transaction<'_>) -> DbResult<()> + Send,
) -> DbResult<LibraryQueueEditResult> {
    let now = now_epoch_ms();
    db.write(|tx| {
        guard(tx)?;
        crate::library::validate_track_fences(tx,tracks)?;
        if matches!(edit, LibraryQueueEdit::Undo) {
            return apply_undo_tx(tx, queue_id, expected_revision, now);
        }
        let previous = expect_queue_revision(tx, queue_id, expected_revision)?;
        prepare_reorder_temp_tables(tx)?;

        let mut changed = false;
        let mut reached_end = false;
        let prev_hist_id = latest_history_id(tx, queue_id, previous.revision)?;

        match edit {
            LibraryQueueEdit::Select { entry_id } => {
                let _pos = lookup_entry_position(tx, queue_id, &entry_id, "position")?;
                if previous.selected_entry_id.as_deref() != Some(entry_id.as_str()) {
                    tx.execute(
                        "UPDATE queues SET selected_entry = ?1, updated_at = ?2 WHERE id = ?3",
                        params![entry_id, now, queue_id],
                    )?;
                    changed = true;
                }
            }
            LibraryQueueEdit::Step { direction, wrap } => {
                if direction != 1 && direction != -1 {
                    return Err(DbError::invalid_arg("step direction must be +1 or -1"));
                }
                let forward = direction == 1;
                let anchor_pos = if previous.index < 0 {
                    if forward { -1 } else { previous.total as i64 }
                } else {
                    previous.index
                };
                let next_eid: Option<String> = if forward {
                    tx.query_row(
                        "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 AND position > ?2 ORDER BY position ASC LIMIT 1",
                        params![queue_id, anchor_pos],
                        |r| r.get(0),
                    )
                    .optional()?
                } else {
                    tx.query_row(
                        "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 AND position < ?2 ORDER BY position DESC LIMIT 1",
                        params![queue_id, anchor_pos],
                        |r| r.get(0),
                    )
                    .optional()?
                };
                let chosen = match next_eid {
                    Some(e) => Some(e),
                    None if wrap && previous.total > 0 => {
                        let sql = if forward {
                            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 ORDER BY position ASC LIMIT 1"
                        } else {
                            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 ORDER BY position DESC LIMIT 1"
                        };
                        tx.query_row(sql, params![queue_id], |r| r.get(0)).optional()?
                    }
                    None => None,
                };
                reached_end = chosen.is_none();
                if let Some(eid) = chosen
                    && previous.selected_entry_id.as_deref() != Some(eid.as_str())
                {
                    tx.execute(
                        "UPDATE queues SET selected_entry = ?1, updated_at = ?2 WHERE id = ?3",
                        params![eid, now, queue_id],
                    )?;
                    changed = true;
                }
            }
            LibraryQueueEdit::Insert {
                mut items,
                before_entry_id,
                after_entry_id,
                preserve_duplicates,
                is_extension,
            } => {
                if is_extension && !preserve_duplicates && !items.is_empty() {
                    let mut known: HashSet<String> = HashSet::new();
                    let mut stmt = tx.prepare_cached(
                        "SELECT DISTINCT track_id FROM queue_entries WHERE queue_id = ?1",
                    )?;
                    for row in stmt.query_map(params![queue_id], |r| r.get::<_, String>(0))? {
                        known.insert(row?);
                    }
                    items.retain(|it| known.insert(it.track_id.clone()));
                }
                if !items.is_empty() {
                    let mut prepared: Vec<PreparedEntry> = items
                        .into_iter()
                        
                        .map(|it| PreparedEntry {
                            entry_id: Uuid::new_v4().to_string(),
                            track_id: it.track_id,
                            snapshot_json: it.snapshot_json,
                        })
                        .collect();
                    if is_extension && previous.ordering == QueueOrder::Shuffle {
                        prepared.shuffle(&mut rand::rng());
                    }

                    let anchor = before_entry_id.as_deref().or(after_entry_id.as_deref());
                    let delta = i64::from(after_entry_id.is_some());
                    let insert_pos = match anchor {
                        Some(eid) => lookup_entry_position(tx, queue_id, eid, "position")? + delta,
                        None => previous.total as i64,
                    };
                    let insert_orig = match anchor {
                        Some(eid) => {
                            lookup_entry_position(tx, queue_id, eid, "original_position")? + delta
                        }
                        None => previous.total as i64,
                    };

                    let count = prepared.len() as i64;
                    shift_column_tx(tx, queue_id, "position", insert_pos, count)?;
                    shift_column_tx(tx, queue_id, "original_position", insert_orig, count)?;

                    let mut ins_e = tx.prepare_cached(
                        "INSERT INTO queue_entries(queue_id, position, original_position, entry_id, track_id)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                    )?;
                    let mut ins_s = tx.prepare_cached(
                        "INSERT INTO queue_snapshots(queue_id, entry_id, payload_json) VALUES (?1, ?2, ?3)",
                    )?;
                    let mut inserted_ids = Vec::with_capacity(prepared.len());
                    for (offset, p) in prepared.iter().enumerate() {
                        let o = offset as i64;
                        ins_e.execute(params![
                            queue_id,
                            insert_pos + o,
                            insert_orig + o,
                            p.entry_id,
                            p.track_id,
                        ])?;
                        if let Some(ref snap) = p.snapshot_json {
                            ins_s.execute(params![queue_id, p.entry_id, snap])?;
                        }
                        inserted_ids.push(p.entry_id.clone());
                    }
                    drop(ins_e);
                    drop(ins_s);

                    tx.execute(
                        "UPDATE queues SET total_count = total_count + ?1, updated_at = ?2 WHERE id = ?3",
                        params![count, now, queue_id],
                    )?;

                    if is_extension
                        && previous.ordering == QueueOrder::Shuffle
                        && anchor.is_none()
                    {
                        let shuffle_start = if previous.index < 0 {
                            0
                        } else {
                            previous.index + 2
                        };
                        if (previous.total as i64 + count) > shuffle_start + 1 {
                            shuffle_tail_from_tx(tx, queue_id, shuffle_start)?;
                        }
                    }

                    if !is_extension {
                        let hist_payload = serde_json::json!({
                            "previousHistoryId": prev_hist_id,
                            "total": previous.total,
                            "order": previous.ordering.as_str(),
                            "playMode": previous.play_mode.map(QueuePlayMode::as_str),
                            "selectedEntryId": previous.selected_entry_id,
                            "entryIds": inserted_ids,
                        });
                        record_history_tx(
                            tx,
                            queue_id,
                            previous.revision + 1,
                            "insert",
                            &hist_payload.to_string(),
                            None,
                            now,
                        )?;
                    }
                    changed = true;
                }
            }
            LibraryQueueEdit::Remove { entry_ids } => {
                if entry_ids.len() > MAX_QUEUE_REMOVE_BATCH {
                    return Err(DbError::Capacity(format!(
                        "removal batch {} exceeds {MAX_QUEUE_REMOVE_BATCH}",
                        entry_ids.len()
                    )));
                }
                if !entry_ids.is_empty() {
                    let unique: HashSet<&str> = entry_ids.iter().map(String::as_str).collect();
                    for eid in &unique {
                        let _ = lookup_entry_position(tx, queue_id, eid, "position")?;
                    }
                    let hist_payload = serde_json::json!({
                        "previousHistoryId": prev_hist_id,
                        "total": previous.total,
                        "order": previous.ordering.as_str(),
                        "playMode": previous.play_mode.map(QueuePlayMode::as_str),
                        "selectedEntryId": previous.selected_entry_id,
                    });
                    record_history_tx(
                        tx,
                        queue_id,
                        previous.revision + 1,
                        "remove",
                        &hist_payload.to_string(),
                        Some(&entry_ids),
                        now,
                    )?;
                    remove_entries_tx(tx, queue_id, &entry_ids)?;
                    tx.execute(
                        "UPDATE queues SET total_count = total_count - ?1, updated_at = ?2 WHERE id = ?3",
                        params![unique.len() as i64, now, queue_id],
                    )?;
                    changed = true;
                }
            }
            LibraryQueueEdit::Move {
                entry_id,
                before_entry_id,
            } => {
                let from = lookup_entry_position(tx, queue_id, &entry_id, "position")?;
                let target = match before_entry_id.as_deref() {
                    Some(b) => lookup_entry_position(tx, queue_id, b, "position")?,
                    None => previous.total as i64,
                };
                if target != from && target != from + 1 {
                    let before_pos_eid: Option<String> = tx
                        .query_row(
                            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 AND position = ?2",
                            params![queue_id, from + 1],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let from_orig =
                        lookup_entry_position(tx, queue_id, &entry_id, "original_position")?;
                    let before_orig_eid: Option<String> = tx
                        .query_row(
                            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 AND original_position = ?2",
                            params![queue_id, from_orig + 1],
                            |r| r.get(0),
                        )
                        .optional()?;

                    let hist_payload = serde_json::json!({
                        "previousHistoryId": prev_hist_id,
                        "total": previous.total,
                        "order": previous.ordering.as_str(),
                        "playMode": previous.play_mode.map(QueuePlayMode::as_str),
                        "selectedEntryId": previous.selected_entry_id,
                        "entryId": entry_id,
                        "beforePositionEntryId": before_pos_eid,
                        "beforeOriginalEntryId": before_orig_eid,
                    });
                    record_history_tx(
                        tx,
                        queue_id,
                        previous.revision + 1,
                        "move",
                        &hist_payload.to_string(),
                        None,
                        now,
                    )?;

                    for col in ["position", "original_position"] {
                        let anchor = match before_entry_id.as_deref() {
                            Some(b) => lookup_entry_position(tx, queue_id, b, col)?,
                            None => previous.total as i64,
                        };
                        move_column_tx(tx, queue_id, &entry_id, col, anchor)?;
                    }
                    changed = true;
                }
            }
            LibraryQueueEdit::Mode { play_mode, order } => {
                let effective_order = match play_mode {
                    Some(QueuePlayMode::Shuffle) => QueueOrder::Shuffle,
                    Some(_) => QueueOrder::Original,
                    None => order,
                };
                let effective_mode = match play_mode {
                    Some(m) => Some(m),
                    None => match previous.play_mode {
                        None => None,
                        Some(_) if effective_order == QueueOrder::Shuffle => {
                            Some(QueuePlayMode::Shuffle)
                        }
                        Some(QueuePlayMode::Shuffle) => Some(QueuePlayMode::Sequential),
                        Some(other) => Some(other),
                    },
                };

                if effective_mode != previous.play_mode {
                    tx.execute(
                        "UPDATE queues SET play_mode = ?1, updated_at = ?2 WHERE id = ?3",
                        params![effective_mode.map(QueuePlayMode::as_str), now, queue_id],
                    )?;
                    changed = true;
                }
                if effective_order != previous.ordering {
                    let hist_payload = serde_json::json!({
                        "previousHistoryId": prev_hist_id,
                        "total": previous.total,
                        "order": previous.ordering.as_str(),
                        "playMode": previous.play_mode.map(QueuePlayMode::as_str),
                        "selectedEntryId": previous.selected_entry_id,
                    });
                    record_history_tx(
                        tx,
                        queue_id,
                        previous.revision + 1,
                        "order",
                        &hist_payload.to_string(),
                        Some(&[]), // captures all rows cleanly
                        now,
                    )?;
                    if effective_order == QueueOrder::Shuffle {
                        shuffle_all_pin_selected_tx(
                            tx,
                            queue_id,
                            previous.selected_entry_id.as_deref(),
                        )?;
                    } else {
                        tx.execute(
                            "INSERT INTO queue_reorder(entry_id, position)
                             SELECT entry_id, original_position FROM queue_entries WHERE queue_id = ?1",
                            params![queue_id],
                        )?;
                        apply_reorder_tx(tx, queue_id, "position")?;
                    }
                    tx.execute(
                        "UPDATE queues SET ordering = ?1, updated_at = ?2 WHERE id = ?3",
                        params![effective_order.as_str(), now, queue_id],
                    )?;
                    changed = true;
                }
            }
            LibraryQueueEdit::Clear => {
                if previous.total > 0 {
                    let hist_payload = serde_json::json!({
                        "previousHistoryId": prev_hist_id,
                        "total": previous.total,
                        "order": previous.ordering.as_str(),
                        "playMode": previous.play_mode.map(QueuePlayMode::as_str),
                        "selectedEntryId": previous.selected_entry_id,
                    });
                    record_history_tx(
                        tx,
                        queue_id,
                        previous.revision + 1,
                        "clear",
                        &hist_payload.to_string(),
                        Some(&[]),
                        now,
                    )?;
                    tx.execute("DELETE FROM queue_entries WHERE queue_id = ?1", params![queue_id])?;
                    tx.execute(
                        "UPDATE queues SET total_count = 0, updated_at = ?1 WHERE id = ?2",
                        params![now, queue_id],
                    )?;
                    changed = true;
                }
            }
            LibraryQueueEdit::Undo => unreachable!("handled above"),
        }

        if changed {
            restore_cursor_tx(tx, queue_id, &previous)?;
            tx.execute(
                "UPDATE queues SET revision = revision + 1, updated_at = ?1 WHERE id = ?2",
                params![now, queue_id],
            )?;
        }

        Ok(LibraryQueueEditResult {
            queue: get_queue_snapshot_conn(tx, queue_id)?,
            reached_end,
        })
    })
}

fn apply_undo_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    expected_revision: i64,
    now: i64,
) -> DbResult<LibraryQueueEditResult> {
    let current = expect_queue_revision(tx, queue_id, expected_revision)?;
    let row: Option<(i64, String, String)> = tx
        .query_row(
            "SELECT id, kind, payload_json FROM queue_history
             WHERE queue_id = ?1 AND revision = ?2 ORDER BY id DESC LIMIT 1",
            params![queue_id, expected_revision],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((history_id, kind, payload_str)) = row else {
        return Err(DbError::NotFound(
            "no undoable queue history entry".to_string(),
        ));
    };
    let payload: serde_json::Value = serde_json::from_str(&payload_str)?;
    prepare_reorder_temp_tables(tx)?;

    match kind.as_str() {
        "insert" => {
            let ids: Vec<String> = payload["entryIds"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let removed_count = ids.len() as i64;
            remove_entries_tx(tx, queue_id, &ids)?;
            tx.execute(
                "UPDATE queues SET total_count = total_count - ?1 WHERE id = ?2",
                params![removed_count, queue_id],
            )?;
        }
        "remove" | "order" => {
            restore_history_rows_tx(tx, queue_id, history_id, false)?;
        }
        "clear" => {
            restore_history_rows_tx(tx, queue_id, history_id, true)?;
        }
        "move" => {
            let entry_id = payload["entryId"].as_str().unwrap_or_default();
            for (col, key) in [
                ("position", "beforePositionEntryId"),
                ("original_position", "beforeOriginalEntryId"),
            ] {
                let target = match payload[key].as_str() {
                    Some(before_eid) => lookup_entry_position(tx, queue_id, before_eid, col)?,
                    None => current.total as i64,
                };
                move_column_tx(tx, queue_id, entry_id, col, target)?;
            }
        }
        _ => {
            return Err(DbError::invalid_arg(format!(
                "unknown queue history kind {kind}"
            )));
        }
    }

    let restored_total = payload["total"].as_i64().unwrap_or(current.total as i64);
    let restored_order = if payload["order"].as_str() == Some("shuffle") {
        "shuffle"
    } else {
        "original"
    };
    let restored_selected = payload["selectedEntryId"].as_str();
    let restored_mode = payload["playMode"].as_str();

    tx.execute(
        "UPDATE queues SET total_count = ?1, ordering = ?2, selected_entry = ?3, play_mode = ?4, revision = revision + 1, updated_at = ?5 WHERE id = ?6",
        params![
            restored_total,
            restored_order,
            restored_selected,
            restored_mode,
            now,
            queue_id,
        ],
    )?;
    tx.execute(
        "DELETE FROM queue_history WHERE id = ?1",
        params![history_id],
    )?;

    if let Some(prev_id) = payload["previousHistoryId"].as_i64() {
        tx.execute(
            "UPDATE queue_history SET revision = ?1 WHERE queue_id = ?2 AND id = ?3",
            params![expected_revision + 1, queue_id, prev_id],
        )?;
    }

    Ok(LibraryQueueEditResult {
        queue: get_queue_snapshot_conn(tx, queue_id)?,
        reached_end: false,
    })
}

fn restore_history_rows_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    history_id: i64,
    clear_existing: bool,
) -> DbResult<()> {
    let temp_base: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM queue_entries WHERE queue_id = ?1",
        params![queue_id],
        |r| r.get(0),
    )?;
    if clear_existing {
        tx.execute(
            "DELETE FROM queue_entries WHERE queue_id = ?1",
            params![queue_id],
        )?;
    }
    tx.execute(
        "INSERT INTO queue_entries(queue_id, position, original_position, entry_id, track_id)
         SELECT ?1, -?2 - row_number() OVER (ORDER BY h.position), -?2 - row_number() OVER (ORDER BY h.position), h.entry_id, h.track_id
         FROM queue_history_entries h
         WHERE h.history_id = ?3
           AND NOT EXISTS (SELECT 1 FROM queue_entries q WHERE q.queue_id = ?1 AND q.entry_id = h.entry_id)",
        params![queue_id, temp_base, history_id],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO queue_snapshots(queue_id, entry_id, payload_json)
         SELECT q.queue_id, h.entry_id, h.snapshot_json
         FROM queue_history_entries h
         JOIN queue_entries q ON q.entry_id = h.entry_id
         WHERE h.history_id = ?1 AND q.queue_id = ?2 AND q.position < 0 AND h.snapshot_json IS NOT NULL",
        params![history_id, queue_id],
    )?;

    for col in ["position", "original_position"] {
        tx.execute("DELETE FROM queue_restore_gaps", [])?;
        let gaps_sql = format!(
            "INSERT INTO queue_restore_gaps(position, delta)
             SELECT threshold, max(delta) FROM (
                SELECT {col} - row_number() OVER (ORDER BY {col}) + 1 AS threshold,
                       row_number() OVER (ORDER BY {col}) AS delta
                FROM queue_history_entries WHERE history_id = ?1
             ) GROUP BY threshold"
        );
        tx.execute(&gaps_sql, params![history_id])?;

        let reorder_sql = format!(
            "INSERT INTO queue_reorder(entry_id, position)
             SELECT q.entry_id,
                    q.{col} + COALESCE((SELECT delta FROM queue_restore_gaps WHERE position <= q.{col} ORDER BY position DESC LIMIT 1), 0)
             FROM queue_entries q
             WHERE q.queue_id = ?1
               AND q.{col} >= 0
               AND NOT EXISTS (SELECT 1 FROM queue_history_entries h WHERE h.history_id = ?2 AND h.entry_id = q.entry_id)
             UNION ALL
             SELECT entry_id, {col} FROM queue_history_entries WHERE history_id = ?2"
        );
        tx.execute(&reorder_sql, params![queue_id, history_id])?;
        apply_reorder_tx(tx, queue_id, col)?;
    }
    tx.execute("DELETE FROM queue_restore_gaps", [])?;
    Ok(())
}

fn prepare_reorder_temp_tables(tx: &Transaction<'_>) -> DbResult<()> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS queue_reorder(entry_id TEXT PRIMARY KEY, position INTEGER NOT NULL);
         DELETE FROM queue_reorder;
         CREATE TEMP TABLE IF NOT EXISTS queue_restore_gaps(position INTEGER PRIMARY KEY, delta INTEGER NOT NULL);
         DELETE FROM queue_restore_gaps;",
    )?;
    Ok(())
}

fn apply_reorder_tx(tx: &Transaction<'_>, queue_id: &str, col: &str) -> DbResult<()> {
    let stage_sql = format!(
        "UPDATE queue_entries SET {col} = -{col} - 1
         WHERE queue_id = ?1 AND entry_id IN (
            SELECT q.entry_id FROM queue_reorder r
            JOIN queue_entries q ON q.entry_id = r.entry_id
            WHERE q.queue_id = ?1 AND q.{col} >= 0 AND q.{col} <> r.position
         )"
    );
    tx.execute(&stage_sql, params![queue_id])?;

    let apply_sql = format!(
        "UPDATE queue_entries SET {col} = (SELECT position FROM queue_reorder WHERE queue_reorder.entry_id = queue_entries.entry_id)
         WHERE queue_id = ?1 AND {col} < 0"
    );
    tx.execute(&apply_sql, params![queue_id])?;
    tx.execute("DELETE FROM queue_reorder", [])?;
    Ok(())
}

fn shift_column_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    col: &str,
    start: i64,
    by: i64,
) -> DbResult<()> {
    if by == 0 {
        return Ok(());
    }
    let stage_sql =
        format!("UPDATE queue_entries SET {col} = -{col} - 1 WHERE queue_id = ?1 AND {col} >= ?2");
    tx.execute(&stage_sql, params![queue_id, start])?;
    let apply_sql = format!(
        "UPDATE queue_entries SET {col} = -{col} - 1 + ?1 WHERE queue_id = ?2 AND {col} < 0"
    );
    tx.execute(&apply_sql, params![by, queue_id])?;
    Ok(())
}

fn remove_entries_tx(tx: &Transaction<'_>, queue_id: &str, entry_ids: &[String]) -> DbResult<()> {
    if entry_ids.is_empty() {
        return Ok(());
    }
    let json = serde_json::to_string(entry_ids)?;
    let (min_pos, min_orig): (Option<i64>, Option<i64>) = tx.query_row(
        "SELECT min(position), min(original_position) FROM queue_entries
         WHERE queue_id = ?1 AND entry_id IN (SELECT value FROM json_each(?2))",
        params![queue_id, json],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    tx.execute(
        "DELETE FROM queue_entries WHERE queue_id = ?1 AND entry_id IN (SELECT value FROM json_each(?2))",
        params![queue_id, json],
    )?;
    tx.execute(
        "DELETE FROM queue_snapshots WHERE queue_id = ?1 AND entry_id IN (SELECT value FROM json_each(?2))",
        params![queue_id, json],
    )?;
    if let (Some(mp), Some(mo)) = (min_pos, min_orig) {
        normalize_column_tx(tx, queue_id, "position", mp)?;
        normalize_column_tx(tx, queue_id, "original_position", mo)?;
    }
    Ok(())
}

fn normalize_column_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    col: &str,
    start: i64,
) -> DbResult<()> {
    let sql = format!(
        "INSERT INTO queue_reorder(entry_id, position)
         SELECT entry_id, row_number() OVER (ORDER BY {col}) - 1 + ?1
         FROM queue_entries WHERE queue_id = ?2 AND {col} >= ?1"
    );
    tx.execute(&sql, params![start, queue_id])?;
    apply_reorder_tx(tx, queue_id, col)?;
    Ok(())
}

fn move_column_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    entry_id: &str,
    col: &str,
    target: i64,
) -> DbResult<()> {
    let from = lookup_entry_position(tx, queue_id, entry_id, col)?;
    if target == from || target == from + 1 {
        return Ok(());
    }
    let forward = target > from;
    let start = if forward { from + 1 } else { target };
    let end = if forward { target - 1 } else { from - 1 };
    let dest = if forward { target - 1 } else { target };

    let park_sql = format!(
        "UPDATE queue_entries SET {col} = -{col} - 1 WHERE queue_id = ?1 AND entry_id = ?2"
    );
    tx.execute(&park_sql, params![queue_id, entry_id])?;

    let stage_sql = format!(
        "UPDATE queue_entries SET {col} = -{col} - 1 WHERE queue_id = ?1 AND {col} BETWEEN ?2 AND ?3"
    );
    tx.execute(&stage_sql, params![queue_id, start, end])?;

    let delta = if forward { -1i64 } else { 1i64 };
    let shift_sql = format!(
        "UPDATE queue_entries SET {col} = -{col} - 1 + ?1 WHERE queue_id = ?2 AND {col} BETWEEN ?3 AND ?4"
    );
    tx.execute(&shift_sql, params![delta, queue_id, -end - 1, -start - 1])?;

    let place_sql =
        format!("UPDATE queue_entries SET {col} = ?1 WHERE queue_id = ?2 AND entry_id = ?3");
    tx.execute(&place_sql, params![dest, queue_id, entry_id])?;
    Ok(())
}

fn shuffle_all_pin_selected_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    selected_entry_id: Option<&str>,
) -> DbResult<()> {
    let mut entry_ids: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 ORDER BY position ASC",
        )?;
        stmt.query_map(params![queue_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if entry_ids.is_empty() {
        return Ok(());
    }
    let mut rng = rand::rng();
    if let Some(sel) = selected_entry_id
        && let Some(pos) = entry_ids.iter().position(|e| e == sel)
    {
        entry_ids.swap(0, pos);
        entry_ids[1..].shuffle(&mut rng);
    } else {
        entry_ids.shuffle(&mut rng);
    }
    let mut ins =
        tx.prepare_cached("INSERT INTO queue_reorder(entry_id, position) VALUES (?1, ?2)")?;
    for (idx, eid) in entry_ids.into_iter().enumerate() {
        ins.execute(params![eid, idx as i64])?;
    }
    drop(ins);
    apply_reorder_tx(tx, queue_id, "position")
}

fn shuffle_tail_from_tx(tx: &Transaction<'_>, queue_id: &str, start_pos: i64) -> DbResult<()> {
    let mut entry_ids: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 AND position >= ?2 ORDER BY position ASC",
        )?;
        stmt.query_map(params![queue_id, start_pos], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if entry_ids.len() <= 1 {
        return Ok(());
    }
    entry_ids.shuffle(&mut rand::rng());
    let mut ins =
        tx.prepare_cached("INSERT INTO queue_reorder(entry_id, position) VALUES (?1, ?2)")?;
    for (idx, eid) in entry_ids.into_iter().enumerate() {
        ins.execute(params![eid, start_pos + idx as i64])?;
    }
    drop(ins);
    apply_reorder_tx(tx, queue_id, "position")
}

fn restore_cursor_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    previous: &LibraryQueueSnapshot,
) -> DbResult<()> {
    if let Some(ref sel) = previous.selected_entry_id {
        let still_exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM queue_entries WHERE queue_id = ?1 AND entry_id = ?2",
                params![queue_id, sel],
                |r| r.get(0),
            )
            .optional()?;
        if still_exists.is_some() {
            return Ok(());
        }
    }
    let fallback: Option<String> = tx
        .query_row(
            "SELECT entry_id FROM queue_entries WHERE queue_id = ?1 ORDER BY abs(position - ?2), position DESC LIMIT 1",
            params![queue_id, previous.index.max(0)],
            |r| r.get(0),
        )
        .optional()?;
    tx.execute(
        "UPDATE queues SET selected_entry = ?1 WHERE id = ?2",
        params![fallback, queue_id],
    )?;
    Ok(())
}

fn record_history_tx(
    tx: &Transaction<'_>,
    queue_id: &str,
    revision: i64,
    kind: &str,
    payload_json: &str,
    capture_entry_ids: Option<&[String]>,
    now: i64,
) -> DbResult<i64> {
    tx.execute(
        "INSERT INTO queue_history(queue_id, revision, kind, payload_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![queue_id, revision, kind, payload_json, now],
    )?;
    let history_id = tx.last_insert_rowid();
    if let Some(ids) = capture_entry_ids {
        if ids.is_empty() {
            tx.execute(
                "INSERT INTO queue_history_entries(history_id, position, original_position, entry_id, track_id, snapshot_json)
                 SELECT ?1, q.position, q.original_position, q.entry_id, q.track_id, s.payload_json
                 FROM queue_entries q
                 LEFT JOIN queue_snapshots s ON s.queue_id = q.queue_id AND s.entry_id = q.entry_id
                 WHERE q.queue_id = ?2",
                params![history_id, queue_id],
            )?;
        } else {
            let json = serde_json::to_string(ids)?;
            tx.execute(
                "INSERT INTO queue_history_entries(history_id, position, original_position, entry_id, track_id, snapshot_json)
                 SELECT ?1, q.position, q.original_position, q.entry_id, q.track_id, s.payload_json
                 FROM queue_entries q
                 LEFT JOIN queue_snapshots s ON s.queue_id = q.queue_id AND s.entry_id = q.entry_id
                 WHERE q.queue_id = ?2 AND q.entry_id IN (SELECT value FROM json_each(?3))",
                params![history_id, queue_id, json],
            )?;
        }
    }
    tx.execute(
        "DELETE FROM queue_history WHERE queue_id = ?1 AND id NOT IN
         (SELECT id FROM queue_history WHERE queue_id = ?1 ORDER BY id DESC LIMIT ?2)",
        params![queue_id, MAX_QUEUE_HISTORY as i64],
    )?;
    Ok(history_id)
}

fn latest_history_id(tx: &Transaction<'_>, queue_id: &str, revision: i64) -> DbResult<Option<i64>> {
    tx.query_row(
        "SELECT id FROM queue_history WHERE queue_id = ?1 AND revision = ?2 ORDER BY id DESC LIMIT 1",
        params![queue_id, revision],
        |r| r.get(0),
    )
    .optional()
    .map_err(DbError::from)
}

fn expect_queue_revision(
    tx: &Transaction<'_>,
    queue_id: &str,
    expected: i64,
) -> DbResult<LibraryQueueSnapshot> {
    let snap = get_queue_snapshot_conn(tx, queue_id)?;
    if snap.revision != expected {
        return Err(DbError::StaleRevision {
            expected,
            actual: snap.revision,
        });
    }
    Ok(snap)
}

fn lookup_entry_position(
    tx: &Transaction<'_>,
    queue_id: &str,
    entry_id: &str,
    col: &str,
) -> DbResult<i64> {
    let sql = format!("SELECT {col} FROM queue_entries WHERE queue_id = ?1 AND entry_id = ?2");
    tx.query_row(&sql, params![queue_id, entry_id], |r| r.get::<_, i64>(0))
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("queue {queue_id} entry {entry_id}")))
}

/// Registers active queue IDs held by `owner` (preventing GC).
pub fn set_queue_references(db: &TwilightDb, owner: &str, queue_ids: &[String]) -> DbResult<()> {
    let now = now_epoch_ms();
    db.write(|tx| {
        tx.execute(
            "DELETE FROM queue_references WHERE owner = ?1",
            params![owner],
        )?;
        if !queue_ids.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO queue_references(owner, queue_id, updated_at)
                 SELECT ?1, id, ?2 FROM queues WHERE state = 'ready' AND id = ?3",
            )?;
            for qid in queue_ids {
                stmt.execute(params![owner, now, qid])?;
            }
        }
        Ok(())
    })
}

/// Browse the entire queue under a single SQLite snapshot. IDs in the wire rows are queue
/// occurrences; absolute positions remain valid even when a search returns a sparse page.
pub fn read_remote_queue_page(db:&TwilightDb,id:&str,offset:usize,limit:usize,search:Option<&str>)->DbResult<serde_json::Value>{
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;
        let queue=get_queue_snapshot_conn(&tx,id)?;
        let limit=limit.clamp(1,100);
        let needle=search.unwrap_or("").trim().to_lowercase();
        let mut matched=0usize;let mut out=Vec::new();
        let mut cursor=if needle.is_empty(){offset.min(queue.total)}else{0};
        while cursor<queue.total{
            let batch=if needle.is_empty(){limit}else{LIBRARY_MAX_PAGE_SIZE};
            let rows=load_queue_entries_range(&tx,id,cursor,batch)?;
            if rows.is_empty(){break;}cursor+=rows.len();
            for row in rows{
                let meta=row.snapshot_json.as_deref().and_then(|s|serde_json::from_str::<serde_json::Value>(s).ok()).unwrap_or_default();
                let (title,artist,album,duration)=if let Some(t)=&row.track{(t.title.as_str(),t.artist.as_str(),t.album.as_str(),t.duration)}else{
                    (meta["title"].as_str().unwrap_or(&row.track_id),meta["artist"].as_str().unwrap_or(""),meta["album"].as_str().unwrap_or(""),meta["duration"].as_f64().unwrap_or(0.))};
                if !needle.is_empty()&&![title,artist,album].iter().any(|s|s.to_lowercase().contains(&needle)){continue;}
                if (needle.is_empty()||matched>=offset)&&out.len()<limit{out.push(serde_json::json!({"id":row.entry_id,"recordingId":row.track_id,"index":row.position,"title":title,"artist":artist,"album":album,"duration":duration}));}
                matched+=1;
            }
            if needle.is_empty(){break;}
        }
        let total=if needle.is_empty(){queue.total}else{matched};
        let result=serde_json::json!({"items":out,"offset":offset.min(total),"limit":limit,"total":total,"revision":queue.revision,"index":queue.index}); tx.commit()?;Ok(result)
    })
}

/// Stage the original remote library's ordered query, checking the library revision before
/// reading any row ID. Keep only the compact ID snapshot in memory, not every track's metadata.
pub fn create_remote_library_view_queue(db:&TwilightDb,view:&crate::library::QueryWindowSnapshot,index:usize,order:QueueOrder,mode:QueuePlayMode)->DbResult<LibraryQueueSnapshot>{
    if index>=view.total{return Err(DbError::invalid_arg("remote selection is outside the library view"));}
    create_library_view_queue(db,view,index,order,mode,"remote-library")
}

/// Stage a captured library query, retaining its entire order and selected ordinal.
pub fn create_library_view_queue(db:&TwilightDb,view:&crate::library::QueryWindowSnapshot,index:usize,order:QueueOrder,mode:QueuePlayMode,source:&str)->DbResult<LibraryQueueSnapshot>{
    create_fenced_view_queue(db,view,&crate::library::QueryFence::library(view.library_revision),Some(index),order,mode,source,&std::sync::atomic::AtomicBool::new(false))
}

/// None leaves the entire order eligible for a shuffle start; Some(0) deliberately starts
/// with the first displayed song even when continuing in shuffle mode.
pub fn create_fenced_view_queue(db:&TwilightDb,view:&crate::library::QueryWindowSnapshot,fence:&crate::library::QueryFence,selected:Option<usize>,order:QueueOrder,mode:QueuePlayMode,source:&str,cancel:&std::sync::atomic::AtomicBool)->DbResult<LibraryQueueSnapshot>{
    if view.total==0 || selected.is_some_and(|i|i>=view.total){return Err(DbError::invalid_arg("当前列表没有所选歌曲"));}
    db.write(|tx|{
        let check=||if cancel.load(std::sync::atomic::Ordering::Acquire){Err(DbError::invalid_arg("播放请求已取消"))}else{Ok(())};
        check()?;fence.check(tx)?;
        let mut ids=tx.prepare_cached("SELECT id FROM tracks WHERE rowid_seq=?1")?;
        let queue=create_queue_from_rows(tx,None,view.total,order,Some(mode),selected,source,None,None,|i|{
            check()?;
            let track_id=ids.query_row([view.rowids[i]],|row|row.get(0))?;
            Ok(QueueInsertItem{track_id,snapshot_json:None})
        })?;
        check()?;Ok(queue)
    })
}

/// Retires unreferenced `ready` queues older than `older_than_ms` (`1h` default) to `abandoned`
/// and deletes expired `abandoned` rows.
pub fn collect_queue_garbage(db: &TwilightDb, older_than_ms: i64) -> DbResult<usize> {
    let now = now_epoch_ms();
    let cutoff = now - older_than_ms.max(0);
    db.write(|tx| {
        tx.execute(
            "DELETE FROM queues WHERE state = 'abandoned' AND updated_at < ?1",
            params![cutoff],
        )?;
        let retired = tx.execute(
            "UPDATE queues SET state = 'abandoned', updated_at = ?2
             WHERE state = 'ready' AND created_at < ?1
               AND NOT EXISTS (SELECT 1 FROM queue_references r WHERE r.queue_id = queues.id)",
            params![cutoff, now],
        )?;
        Ok(retired)
    })
}

/// Native 2-slot playback queue maintainer: keeps the full 100k+ queue in SQLite while
/// exposing only `[active, next]` for gapless audio engine binding.
#[derive(Debug, Clone)]
pub struct LibraryNativeQueueMaintainer {
    queue_id: String,
    window: Arc<QueuePlaybackWindow>,
}

impl LibraryNativeQueueMaintainer {
    /// Binds to an existing queue and hydrates its initial 2-slot playback window.
    pub fn bind(db: &TwilightDb, queue_id: impl Into<String>) -> DbResult<Self> {
        let queue_id = queue_id.into();
        let window = get_queue_playback_window(db, &queue_id)?;
        Ok(Self {
            queue_id,
            window: Arc::new(window),
        })
    }

    /// Returns the bound queue ID.
    pub fn queue_id(&self) -> &str {
        &self.queue_id
    }

    /// Returns the cached 2-slot window without querying SQLite.
    pub fn current_window(&self) -> Option<&QueuePlaybackWindow> {
        Some(&self.window)
    }

    /// Keeps a hydrated window alive outside the maintainer lock. Every successful
    /// rebind publishes a new allocation, even for edits that leave the queue revision intact.
    pub fn shared_window(&self) -> Arc<QueuePlaybackWindow> {
        Arc::clone(&self.window)
    }

    /// Refreshes the 2-slot (`current` + `next`) window from SQLite.
    pub fn rebind_window(&mut self, db: &TwilightDb) -> DbResult<&QueuePlaybackWindow> {
        let window = get_queue_playback_window(db, &self.queue_id)?;
        self.window = Arc::new(window);
        Ok(&self.window)
    }

    /// Advances playback to the next track respecting `play_mode` (`RepeatOne`, `Loop`,
    /// `Sequential`, `Shuffle`) and returns the newly bound 2-slot window (or `reached_end`).
    pub fn on_track_ended(&mut self, db: &TwilightDb) -> DbResult<(QueuePlaybackWindow, bool)> {
        let snap = get_queue_snapshot(db, &self.queue_id)?;
        let mode = snap.play_mode.unwrap_or(QueuePlayMode::Sequential);
        if mode == QueuePlayMode::RepeatOne {
            let win = self.rebind_window(db)?.clone();
            return Ok((win, false));
        }
        let wrap = matches!(mode, QueuePlayMode::Loop | QueuePlayMode::Shuffle);
        let res = edit_library_queue(
            db,
            &self.queue_id,
            snap.revision,
            LibraryQueueEdit::Step { direction: 1, wrap },
        )?;
        let win = self.rebind_window(db)?.clone();
        Ok((win, res.reached_end))
    }
}

/// Original home: the local song queue follows import sequence; playing a gallery tile uses
/// the complete album in disc/track/natural-filename order, never the visible six/five slots.
pub fn create_home_shelf_queue(db:&TwilightDb,revision:i64,album:Option<&str>,selected:Option<&str>,mode:QueuePlayMode)->DbResult<LibraryQueueSnapshot>{
 db.write(|tx|{
 let actual=crate::library::get_browse_revision_conn(tx,"library")?;
 if actual!=revision{return Err(DbError::StaleRevision{expected:revision,actual});}
 let ids=if let Some(album)=album{
 let mut st=tx.prepare_cached("SELECT id,coalesce(disc_number,0),coalesce(track_number,0),file_name,sort_title_blob,rowid_seq FROM tracks WHERE album_key=?1")?;
 let mut rows=st.query_map([album],|r|Ok((r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,crate::pinyin::build_zh_sort_key(&r.get::<_,String>(3)?),r.get::<_,Vec<u8>>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(0)?)))?.collect::<Result<Vec<_>,_>>()?;
 rows.sort();rows.into_iter().map(|r|r.5).collect::<Vec<_>>()
 }else{let mut st=tx.prepare_cached("SELECT id FROM tracks ORDER BY rowid_seq")?;st.query_map([],|r|r.get(0))?.collect::<Result<Vec<String>,_>>()?};
 let index=match selected{Some(k)=>ids.iter().position(|id|id==k).ok_or_else(||DbError::invalid_arg("当前曲库不包含选择的录音"))?,None if !ids.is_empty()=>0,None=>return Err(DbError::invalid_arg("当前专辑没有可播放的录音"))};
 let metadata=serde_json::json!({"sort":if album.is_some(){"trackNumber"}else{"playlist"},"albumId":album,"contentRevision":revision}).to_string();
 create_queue_from_rows(tx,None,ids.len(),if mode==QueuePlayMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original},Some(mode),Some(index),"library",Some(&metadata),None,|i|Ok(QueueInsertItem{track_id:ids[i].clone(),snapshot_json:None}))
 })
}
