//! A query-owned library snapshot with bounded hydration, independent of a UI window.

use std::collections::BTreeMap;
use std::ops::Range;

use twilight_db::library::{
    CollectionKind, LIBRARY_MAX_PAGE_SIZE, LIBRARY_PAGE_SIZE, LibraryCollectionSummary,
    LibraryPagedReader, LibraryQuery, QueryWindowSnapshot, TrackRecord, browse_collections,
    query_window_snapshot,
};
use twilight_db::queue::QueueInsertItem;
use twilight_db::{DbResult, TwilightDb};

use crate::CoreResult;

/// Alias for [`LibraryCollectionSummary`] used by folder/collection summary helpers.
pub type CollectionSummary = LibraryCollectionSummary;

/// Returns A–Z and `#` bucket track counts computed from `tracks.index_letter`.
///
/// Always populates all 27 canonical keys (`'A'..='Z'` and `'#'`) so UI quick-index rails can
/// distinguish active vs disabled letters directly, even on an empty database.
pub fn index_letter_counts(db: &TwilightDb) -> CoreResult<BTreeMap<char, usize>> {
    let mut counts = BTreeMap::new();
    for ch in 'A'..='Z' {
        counts.insert(ch, 0usize);
    }
    counts.insert('#', 0usize);

    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT index_letter, COUNT(*) FROM tracks GROUP BY index_letter",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?)))?;
        for row in rows {
            let (raw_letter, count) = row?;
            let bucket = raw_letter
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase())
                .filter(|c| c.is_ascii_uppercase())
                .unwrap_or('#');
            *counts.entry(bucket).or_insert(0) += count;
        }
        Ok(())
    })?;
    Ok(counts)
}

/// Returns all real folder collection summaries (`dir_path` groups) from `twilight_db::library::browse_collections`.
pub fn folder_summaries(db: &TwilightDb) -> CoreResult<Vec<LibraryCollectionSummary>> {
    let mut summaries = Vec::new();
    let mut offset = 0usize;
    loop {
        let page = browse_collections(
            db,
            CollectionKind::Folders,
            None,
            offset,
            LIBRARY_MAX_PAGE_SIZE,
        )?;
        let fetched = page.items.len();
        summaries.extend(page.items);
        if fetched == 0 || summaries.len() >= page.total {
            break;
        }
        offset += fetched;
    }
    Ok(summaries)
}

pub struct LibraryView {
    db: TwilightDb,
    snapshot: QueryWindowSnapshot,
    reader: LibraryPagedReader,
    history_revision: Option<i64>,
    versioned_members:bool,
    collection_queue: Option<(Vec<String>, twilight_db::music_search::VersionStamp)>,
}

impl LibraryView {
    pub fn open(db: TwilightDb, query: &LibraryQuery) -> DbResult<Self> {
        let snapshot = query_window_snapshot(&db, query)?;
        Ok(Self {
            db,
            snapshot,
            reader: LibraryPagedReader::new(8),
            versioned_members:false,
            collection_queue: None,
            history_revision: None,
        })
    }

    pub fn from_members(
        db: TwilightDb,
        window: twilight_db::library::CollectionMemberWindow,
    ) -> Self {
        Self {
            db,
            snapshot: window.snapshot,
            reader: LibraryPagedReader::new(8),
            versioned_members:window.versioned_members,
            collection_queue: Some((window.ids, window.versions)),
            history_revision: window.history_revision,
        }
    }

    pub fn collection_queue(
        &self,
    ) -> Option<(&[String], &twilight_db::music_search::VersionStamp)> {
        self.collection_queue
            .as_ref()
            .map(|(ids, versions)| (ids.as_slice(), versions))
    }
    pub fn history_revision(&self) -> Option<i64> {
        self.history_revision
    }
    pub fn total(&self) -> usize {
        self.snapshot.total
    }
    pub fn total_duration(&self) -> f64 {
        self.snapshot.total_duration
    }
    pub fn revision(&self) -> i64 {
        self.snapshot.library_revision
    }

    /// The complete displayed order, captured without hydrating offscreen metadata.
    pub fn query_window(&self)->&QueryWindowSnapshot { &self.snapshot }

    pub fn query_fence(&self)->twilight_db::library::QueryFence {
        twilight_db::library::QueryFence { library_revision:self.revision(), versions:self.collection_queue().filter(|_|self.versioned_members).map(|(_,s)|s.clone()), history_revision:self.history_revision }
    }

    pub fn same_row_order(&self, other: &Self) -> bool {
        self.snapshot.rowids == other.snapshot.rowids
    }

    /// Right-click preserves selection. It uses the selection only when the clicked row is in it.
    pub fn context_tracks(
        &self,
        track_id: &str,
        ranges: &[(usize, usize)],
    ) -> DbResult<(Vec<TrackRecord>, bool)> {
        let clicked = self
            .index_of_track(track_id)?
            .ok_or_else(|| twilight_db::DbError::NotFound(track_id.into()))?;
        self.context_tracks_at(clicked,ranges)
    }
    pub fn context_tracks_at(&self,clicked:usize,ranges:&[(usize,usize)])->DbResult<(Vec<TrackRecord>,bool)> {
        let selected = ranges
            .iter()
            .any(|&(start, end)| start <= clicked && clicked < end);
        let ranges = if selected {
            ranges.to_vec()
        } else {
            vec![(clicked, clicked + 1)]
        };
        Ok((self.selected_tracks(&ranges)?, selected))
    }
    /// Capture every selected row against one database revision, including rows
    /// outside the visible page. Never apply a successful subset of a stale read.
    pub fn selected_tracks(&self, ranges:&[(usize,usize)]) -> DbResult<Vec<TrackRecord>> {
        twilight_db::library::capture_selection_tracks_fenced(&self.db, &self.snapshot,
            ranges.iter().map(|&(start,end)|twilight_db::library::SelectionRange { start, end }).collect(),&self.query_fence())
    }

    /// The SongList companion is available only for local recordings in this table.
    pub fn index_of_local_track(&self,id:&str)->DbResult<Option<usize>>{
        Ok(twilight_db::library::get_track_by_id(&self.db,id)?.filter(|t|t.source=="local").and_then(|t|self.snapshot.rowids.iter().position(|r|*r==t.rowid_seq)))
    }

    pub fn index_of_track(&self, id: &str) -> DbResult<Option<usize>> {
        let track = twilight_db::library::get_track_by_id(&self.db, id)?;
        Ok(track.and_then(|track| {
            self.snapshot
                .rowids
                .iter()
                .position(|row| *row == track.rowid_seq)
        }))
    }

    /// Hydrate only visible pages; the reader retains at most eight 200-row pages.
    pub fn rows(&mut self, range: Range<usize>) -> DbResult<Vec<(usize, TrackRecord)>> {
        let end = range.end.min(self.total());
        if range.start >= end {
            return Ok(Vec::new());
        }
        let mut result = Vec::with_capacity(end - range.start);
        for page in range.start / LIBRARY_PAGE_SIZE..=(end - 1) / LIBRARY_PAGE_SIZE {
            let rows = self
                .reader
                .hydrate_page_cached(&self.db, &self.snapshot, page)?;
            for (offset, track) in rows.iter().enumerate() {
                let index = page * LIBRARY_PAGE_SIZE + offset;
                if range.contains(&index) && index < end {
                    result.push((index, track.clone()));
                }
            }
        }
        Ok(result)
    }

    /// Queue construction reads the complete query, not the currently visible page.
    pub fn queue_items(&mut self) -> DbResult<Vec<QueueInsertItem>> {
        let mut items = Vec::with_capacity(self.total());
        for offset in (0..self.total()).step_by(LIBRARY_PAGE_SIZE) {
            items.extend(
                self.rows(offset..offset + LIBRARY_PAGE_SIZE)?
                    .into_iter()
                    .map(|(_, track)| QueueInsertItem {
                        track_id: track.id,
                        snapshot_json: None,
                    }),
            );
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_db::library::{LibrarySort, SortDirection, TrackInput, upsert_tracks};

    #[test]
    fn paging_search_sort_and_queue_cover_the_entire_library() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
        let tracks: Vec<_> = (0..1207)
            .map(|i| TrackInput {
                id: format!("track-{i:04}"),
                title: format!("Track {i:04}"),
                file_path: format!("D:/music/{i}.flac"),
                duration: 10.0,
                artist: "Artist".into(),
                album: "Album".into(),
                ..Default::default()
            })
            .collect();
        upsert_tracks(&db, &tracks).unwrap();
        let mut view = LibraryView::open(db.clone(), &LibraryQuery::default()).unwrap();
        assert_eq!(view.total(), 1207);
        assert_eq!(view.total_duration(), 12070.0);
        let tail = view.rows(1199..1250).unwrap();
        assert_eq!(tail.len(), 8);
        assert_eq!(tail[0].1.id, "track-1199");
        assert_eq!(tail.last().unwrap().1.id, "track-1206");
        assert_eq!(view.queue_items().unwrap().len(), 1207);
        let mut search = LibraryView::open(
            db.clone(),
            &LibraryQuery {
                search: Some("1206".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(search.rows(0..200).unwrap()[0].1.id, "track-1206");
        let mut reversed = LibraryView::open(
            db,
            &LibraryQuery {
                sort: LibrarySort::Title,
                direction: SortDirection::Desc,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(reversed.rows(0..1).unwrap()[0].1.id, "track-1206");
    }
}
