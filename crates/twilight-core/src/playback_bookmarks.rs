//! SQLite-backed occurrence/track-keyed playback bookmarks & long-track resume offers.

use crate::error::{CoreError, CoreResult};
use parking_lot::Mutex;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use twilight_db::TwilightDb;
use twilight_db::queue::QueueEntryView;
use uuid::Uuid;

pub const MAX_BOOKMARKS: usize = 5_000;
pub const MAX_BOOKMARKS_PER_TRACK: usize = 64;
pub const MAX_BOOKMARK_LABEL_LENGTH: usize = 120;
pub const DEFAULT_LONG_TRACK_RESUME_SECONDS: u64 = 1_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookmarkKind {
    #[default]
    Manual,
    Resume,
}

impl BookmarkKind {
    fn from_note(note: &str) -> Self {
        let trimmed = note.trim();
        if trimmed.eq_ignore_ascii_case("resume") {
            return Self::Resume;
        }
        if let Ok(v) = serde_json::from_str::<Value>(trimmed)
            && v["kind"].as_str() == Some("resume")
        {
            return Self::Resume;
        }
        Self::Manual
    }

    fn as_note(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Resume => "resume",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackBookmark {
    pub id: String,
    pub track_key: String,
    pub track_id: String,
    pub kind: BookmarkKind,
    pub label: String,
    pub position_seconds: f64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeOffer {
    pub bookmark_id: String,
    pub track_id: String,
    pub occurrence_id: String,
    pub position_seconds: f64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BookmarksState {
    pub revision: u64,
    pub track_id: Option<String>,
    pub occurrence_id: Option<String>,
    pub available: bool,
    pub long_track_resume_seconds: u64,
    pub items: Vec<PlaybackBookmark>,
    pub resume_offer: Option<ResumeOffer>,
    pub error: Option<String>,
}

/// The version and queue entry the user saw before issuing a bookmark command.
#[derive(Clone, Debug)]
pub struct BookmarkSelection {
    pub revision: u64,
    pub track_id: Option<String>,
    pub occurrence_id: Option<String>,
}
impl From<&BookmarksState> for BookmarkSelection {
    fn from(s: &BookmarksState) -> Self {
        Self {
            revision: s.revision,
            track_id: s.track_id.clone(),
            occurrence_id: s.occurrence_id.clone(),
        }
    }
}
#[derive(Clone, Debug)]
pub enum BookmarkCommand {
    Add(Option<String>),
    Rename(String, String),
    Remove(String),
    Seek(String),
    AcceptResume,
    DismissResume,
}

pub(crate) fn clamp_bookmark_position(pos: f64) -> f64 {
    if !pos.is_finite() || pos <= 0.0 {
        return 0.0;
    }
    (pos * 1_000.0).round() / 1_000.0
}

pub(crate) fn format_bookmark_label(pos: f64) -> String {
    let total = clamp_bookmark_position(pos).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[path = "bookmark_identity.rs"]
mod identity;

#[derive(Default)]
struct BookmarksRuntime {
    revision: u64,
    long_track_resume_seconds: u64,
    offer_occurrence: Option<String>,
    offer_track: Option<String>,
    offer: Option<ResumeOffer>,
    last_resume_saved: Option<(String, i64)>,
    save_error: Option<String>,
}

/// Frozen when playback enters the occurrence: a rescan must not retarget a
/// later pause/track-change bookmark to an updated database selector.
#[derive(Clone, Debug)]
pub(super) enum ListeningKey {
    Known(String),
    Unavailable,
    Failed(String),
}
pub(crate) struct BookmarksService {
    db: TwilightDb,
    rt: Mutex<BookmarksRuntime>,
}

impl BookmarksService {
    pub(super) fn revision(&self) -> u64 {
        self.rt.lock().revision
    }
    pub fn new(db: TwilightDb) -> Self {
        let recovery_error = twilight_db::bookmark_document::recover(&db)
            .err()
            .map(|e| e.to_string());
        let threshold = twilight_db::personal::get_app_kv_domain(&db, "backup:bookmark-threshold")
            .ok()
            .flatten()
            .and_then(|(_, v)| serde_json::from_str::<u64>(&v).ok())
            .unwrap_or(DEFAULT_LONG_TRACK_RESUME_SECONDS);
        Self {
            db,
            rt: Mutex::new(BookmarksRuntime {
                revision: 1,
                long_track_resume_seconds: threshold,
                save_error: recovery_error,
                ..Default::default()
            }),
        }
    }

    pub fn list_for_entry(
        &self,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
    ) -> CoreResult<BookmarksState> {
        self.list_for_entry_for(
            entry,
            duration_sec,
            live_stream,
            current_pos_sec,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn list_for_entry_for(
        &self,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<BookmarksState> {
        let Some(entry) = entry else {
            let mut rt = self.rt.lock();
            rt.offer_occurrence = None;
            rt.offer_track = None;
            rt.offer = None;
            return Ok(BookmarksState {
                revision: rt.revision,
                long_track_resume_seconds: rt.long_track_resume_seconds,
                available: false,
                ..Default::default()
            });
        };
        let track_key = match identity::resolve_for(&self.db, entry, locale) {
            Ok(key) => key,
            Err(e) if identity::unavailable(&e) => {
                let mut rt = self.rt.lock();
                rt.offer = None;
                rt.offer_occurrence = None;
                rt.offer_track = None;
                return Ok(BookmarksState {
                    revision: rt.revision,
                    track_id: Some(entry.track_id.clone()),
                    occurrence_id: Some(entry.entry_id.clone()),
                    available: false,
                    long_track_resume_seconds: rt.long_track_resume_seconds,
                    error: Some(e.to_string()),
                    ..Default::default()
                });
            }
            Err(e) => return Err(e),
        };
        let items = self.query_bookmarks(&track_key, &entry.track_id)?;
        let mut rt = self.rt.lock();
        let threshold = rt.long_track_resume_seconds;
        // Five seconds is the entry condition, not a deadline for clicking Continue.
        // Seeking back to zero on the same occurrence must not create a new offer.
        if rt.offer_occurrence.as_deref() != Some(&entry.entry_id)
            || rt.offer_track.as_deref() != Some(&entry.track_id)
        {
            rt.offer_occurrence = Some(entry.entry_id.clone());
            rt.offer_track = Some(entry.track_id.clone());
            rt.offer = if !live_stream && duration_sec >= threshold as f64 && current_pos_sec <= 5.0
            {
                items
                    .iter()
                    .find(|b| {
                        b.kind == BookmarkKind::Resume
                            && b.position_seconds >= 15.0
                            && b.position_seconds <= (duration_sec - 10.0).max(15.0)
                    })
                    .map(|b| ResumeOffer {
                        bookmark_id: b.id.clone(),
                        track_id: entry.track_id.clone(),
                        occurrence_id: entry.entry_id.clone(),
                        position_seconds: b.position_seconds,
                        label: b.label.clone(),
                    })
            } else {
                None
            };
        }
        Ok(BookmarksState {
            revision: rt.revision,
            track_id: Some(entry.track_id.clone()),
            occurrence_id: Some(entry.entry_id.clone()),
            available: !live_stream,
            long_track_resume_seconds: threshold,
            items,
            resume_offer: rt.offer.clone(),
            error: rt.save_error.clone(),
        })
    }

    /// Look up marks for a library row without changing the active track's resume offer.
    pub(super) fn library_items(&self,track:&twilight_db::library::TrackRecord,locale:crate::i18n::AppLocale)->CoreResult<Vec<PlaybackBookmark>>{
        match identity::library_key(&self.db,track,locale) {
            Ok(key)=>self.query_bookmarks(&key,&track.id),
            Err(e) if identity::unavailable(&e)=>Ok(Vec::new()),
            Err(e)=>Err(e)
        }
    }
    fn query_bookmarks(
        &self,
        track_key: &str,
        track_id: &str,
    ) -> CoreResult<Vec<PlaybackBookmark>> {
        self.db
            .read(|c| {
                let mut stmt = c.prepare_cached(
                    "SELECT id, track_id, title, position_sec, note, created_at, updated_at
                     FROM bookmarks
                     WHERE track_id = ?1 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL
                     ORDER BY position_sec ASC, created_at ASC",
                )?;
                let rows = stmt
                    .query_map([track_key], |r| {
                        let key: String = r.get(1)?;
                        let note: String = r.get(4)?;
                        Ok(PlaybackBookmark {
                            id: r.get(0)?,
                            track_key: key,
                            track_id: track_id.to_string(),
                            kind: BookmarkKind::from_note(&note),
                            label: r.get(2)?,
                            position_seconds: r.get(3)?,
                            created_at: r.get(5)?,
                            updated_at: r.get(6)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                Ok(rows)
            })
            .map_err(Into::into)
    }

    pub fn add_bookmark(
        &self,
        entry: &QueueEntryView,
        position_sec: f64,
        duration_sec: f64,
        live_stream: bool,
        label: Option<&str>,
        kind: BookmarkKind,
        now_ms: i64,
    ) -> CoreResult<BookmarksState> {
        self.add_bookmark_for(
            entry,
            position_sec,
            duration_sec,
            live_stream,
            label,
            kind,
            now_ms,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn add_bookmark_for(
        &self,
        entry: &QueueEntryView,
        position_sec: f64,
        duration_sec: f64,
        live_stream: bool,
        label: Option<&str>,
        kind: BookmarkKind,
        now_ms: i64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<BookmarksState> {
        if live_stream {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "直播流不支持添加书签",
                    "Bookmarks are not supported for live streams",
                )
                .into(),
            ));
        }
        let pos = clamp_bookmark_position(if duration_sec.is_finite() && duration_sec > 0.0 {
            position_sec.clamp(0.0, duration_sec)
        } else {
            position_sec
        });
        self.store_bookmark(
            &identity::resolve_for(&self.db, entry, locale)?,
            &entry.track_id,
            pos,
            label,
            kind,
            now_ms,
            locale,
        )?;
        self.list_for_entry_for(Some(entry), duration_sec, live_stream, position_sec, locale)
    }

    fn store_bookmark(
        &self,
        track_key: &str,
        track_id: &str,
        pos: f64,
        label: Option<&str>,
        kind: BookmarkKind,
        now_ms: i64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<()> {
        let raw_label = label.unwrap_or("").trim();
        let final_label: String = if raw_label.is_empty() {
            match kind {
                BookmarkKind::Resume => crate::i18n::pick(locale, "续播", "Resume").to_string(),
                BookmarkKind::Manual => format_bookmark_label(pos),
            }
        } else {
            raw_label.chars().take(MAX_BOOKMARK_LABEL_LENGTH).collect()
        };
        let id = Uuid::new_v4().to_string();

        self.db.write(|tx| {
            if kind == BookmarkKind::Resume {
                let mut stmt = tx.prepare_cached(
                    "SELECT id, note FROM bookmarks WHERE track_id = ?1 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL",
                )?;
                let existing = stmt
                    .query_map([track_key], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (existing_id, note) in existing {
                    if BookmarkKind::from_note(&note) == BookmarkKind::Resume {
                        tx.execute("DELETE FROM bookmarks WHERE id = ?1", params![existing_id])?;
                    }
                }
            } else {
                let mut stmt = tx.prepare_cached(
                    "SELECT id, note FROM bookmarks WHERE track_id = ?1 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL ORDER BY created_at ASC",
                )?;
                let existing = stmt
                    .query_map([track_key], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                if existing.len() >= MAX_BOOKMARKS_PER_TRACK {
                    let excess = (existing.len() + 1).saturating_sub(MAX_BOOKMARKS_PER_TRACK);
                    for (existing_id, _) in existing
                        .into_iter()
                        .filter(|(_, note)| BookmarkKind::from_note(note) != BookmarkKind::Resume)
                        .take(excess)
                    {
                        tx.execute("DELETE FROM bookmarks WHERE id = ?1", params![existing_id])?;
                    }
                }
            }

            let total: i64 = tx.query_row("SELECT COUNT(*) FROM bookmarks", [], |r| r.get(0))?;
            if total as usize >= MAX_BOOKMARKS {
                let excess = (total as usize + 1).saturating_sub(MAX_BOOKMARKS);
                let evicted=tx.execute(
                    "DELETE FROM bookmarks WHERE id IN (
                        SELECT id FROM bookmarks WHERE (json_type(CASE WHEN json_valid(note) THEN note END,'$.trackId')='text' OR json_extract(CASE WHEN json_valid(note) THEN note END,'$.bookmarkKeyVersion')=2) AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL ORDER BY updated_at ASC, created_at ASC LIMIT ?1
                    )",
                    params![excess as i64],
                )?;
                if evicted < excess {
                    return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                        locale,
                        "书签已满：请先导出并确认旧书签的归属",
                        "Bookmarks are full: export and verify ownership of older bookmarks first",
                    )));
                }
            }

            tx.execute(
                "INSERT INTO bookmarks(id, track_id, title, position_sec, note, created_at, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![id, track_key, final_label, pos, serde_json::json!({"kind":kind.as_note(),"trackId":track_id,"bookmarkKeyVersion":2}).to_string(), now_ms],
            )?;
            Ok(())
        })?;

        {
            let mut rt = self.rt.lock();
            rt.revision += 1;
        }
        Ok(())
    }

    pub fn rename_bookmark(
        &self,
        bookmark_id: &str,
        new_label: &str,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
        now_ms: i64,
    ) -> CoreResult<BookmarksState> {
        self.rename_bookmark_for(
            bookmark_id,
            new_label,
            entry,
            duration_sec,
            live_stream,
            current_pos_sec,
            now_ms,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn rename_bookmark_for(
        &self,
        bookmark_id: &str,
        new_label: &str,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
        now_ms: i64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<BookmarksState> {
        let trimmed: String = new_label
            .trim()
            .chars()
            .take(MAX_BOOKMARK_LABEL_LENGTH)
            .collect();
        if trimmed.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "书签名称不能为空",
                "Bookmark name cannot be empty",
            )));
        }
        let track_key = identity::resolve_for(
            &self.db,
            entry.ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "当前没有曲目", "No track is currently active")
                        .into(),
                )
            })?,
            locale,
        )?;
        let changed = self.db.write(|tx| {
            tx.execute(
                "UPDATE bookmarks SET title = ?1, updated_at = ?2 WHERE id = ?3 AND track_id = ?4 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL",
                params![trimmed, now_ms, bookmark_id,track_key],
            )
            .map_err(Into::into)
        })?;
        if changed == 0 {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "书签不存在", "Bookmark does not exist").into(),
            ));
        }
        self.rt.lock().revision += 1;
        self.list_for_entry_for(entry, duration_sec, live_stream, current_pos_sec, locale)
    }

    pub fn remove_bookmark(
        &self,
        bookmark_id: &str,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
    ) -> CoreResult<BookmarksState> {
        self.remove_bookmark_for(
            bookmark_id,
            entry,
            duration_sec,
            live_stream,
            current_pos_sec,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn remove_bookmark_for(
        &self,
        bookmark_id: &str,
        entry: Option<&QueueEntryView>,
        duration_sec: f64,
        live_stream: bool,
        current_pos_sec: f64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<BookmarksState> {
        let track_key = identity::resolve_for(
            &self.db,
            entry.ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "当前没有曲目", "No track is currently active")
                        .into(),
                )
            })?,
            locale,
        )?;
        let deleted = self.db.write(|tx| {
            tx.execute("DELETE FROM bookmarks WHERE id = ?1 AND track_id=?2 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL", params![bookmark_id,track_key])
                .map_err(Into::into)
        })?;
        if deleted == 0 {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "书签不存在", "Bookmark does not exist").into(),
            ));
        }
        {
            let mut rt = self.rt.lock();
            if rt
                .offer
                .as_ref()
                .is_some_and(|offer| offer.bookmark_id == bookmark_id)
            {
                rt.offer = None;
            }
            rt.revision += 1;
        }
        self.list_for_entry_for(entry, duration_sec, live_stream, current_pos_sec, locale)
    }

    pub fn bookmark_position(&self, bookmark_id: &str, entry: &QueueEntryView) -> CoreResult<f64> {
        self.bookmark_position_for(bookmark_id, entry, crate::i18n::AppLocale::ZhCn)
    }

    pub fn bookmark_position_for(
        &self,
        bookmark_id: &str,
        entry: &QueueEntryView,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<f64> {
        let track_key = identity::resolve_for(&self.db, entry, locale)?;
        self.db.read(|c| Ok(c.query_row("SELECT position_sec FROM bookmarks WHERE id=?1 AND track_id=?2 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey') IS NULL",params![bookmark_id,track_key],|r|r.get::<_,f64>(0)).optional()?))?
            .ok_or_else(||CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "书签不存在或不属于当前曲目",
                    "Bookmark does not exist or does not belong to the current track",
                )
                .into(),
            ))
    }

    pub(super) fn listening_key(&self, e: &QueueEntryView) -> ListeningKey {
        match identity::resolve(&self.db, e) {
            Ok(k) => ListeningKey::Known(k),
            Err(e) if identity::unavailable(&e) => ListeningKey::Unavailable,
            Err(e) => ListeningKey::Failed(e.to_string()),
        }
    }
    pub(super) fn save_resume_key(
        &self,
        key: &ListeningKey,
        id: &str,
        pos: f64,
        duration: f64,
        live: bool,
        now: i64,
    ) -> CoreResult<()> {
        match key {
            ListeningKey::Known(k) => self.save_resume_boundary(k, id, pos, duration, live, now),
            ListeningKey::Unavailable => Ok(()),
            ListeningKey::Failed(message) if self.eligible_resume(pos, duration, live) => {
                let mut rt = self.rt.lock();
                rt.save_error = Some(message.clone());
                rt.revision += 1;
                Err(CoreError::invalid_arg(message))
            }
            ListeningKey::Failed(_) => Ok(()),
        }
    }
    pub(super) fn save_resume_entry(
        &self,
        e: &QueueEntryView,
        pos: f64,
        duration: f64,
        live: bool,
        now: i64,
    ) -> CoreResult<()> {
        if !self.eligible_resume(pos, duration, live) {
            return Ok(());
        }
        self.save_resume_key(
            &self.listening_key(e),
            &e.track_id,
            pos,
            duration,
            live,
            now,
        )
    }
    pub fn dismiss_offer(&self, occurrence_id: Option<&str>) {
        let mut rt = self.rt.lock();
        rt.offer_occurrence = occurrence_id.map(str::to_owned);
        if rt.offer.take().is_some() {
            rt.revision += 1;
        }
    }

    fn eligible_resume(&self, p: f64, d: f64, live: bool) -> bool {
        !live
            && d.is_finite()
            && p.is_finite()
            && d >= self.rt.lock().long_track_resume_seconds as f64
            && p >= 15.
            && p <= d - 10.
    }
    pub(super) fn save_resume_boundary(
        &self,
        track_key: &str,
        track_id: &str,
        position_sec: f64,
        duration_sec: f64,
        live_stream: bool,
        now_ms: i64,
    ) -> CoreResult<()> {
        if !self.eligible_resume(position_sec, duration_sec, live_stream) {
            return Ok(());
        }
        let position_ms = (position_sec * 1000.).round() as i64;
        {
            let rt = self.rt.lock();
            if rt
                .last_resume_saved
                .as_ref()
                .is_some_and(|(k, pos)| k == track_key && *pos == position_ms)
            {
                return Ok(());
            }
        }
        let result = self.store_bookmark(
            track_key,
            track_id,
            position_ms as f64 / 1000.,
            None,
            BookmarkKind::Resume,
            now_ms,
            crate::i18n::AppLocale::ZhCn,
        );
        let mut rt = self.rt.lock();
        rt.save_error = result.as_ref().err().map(ToString::to_string);
        if result.is_ok() {
            rt.last_resume_saved = Some((track_key.into(), position_ms));
        } else {
            rt.revision += 1;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(track_id: &str, path: &str) -> QueueEntryView {
        QueueEntryView {
            entry_id: format!("occ-{track_id}"),
            position: 0,
            original_position: 0,
            track_id: track_id.into(),
            snapshot_json: Some(
                serde_json::json!({ "filePath": path, "source": "local" }).to_string(),
            ),
            track: None,
        }
    }

    #[test]
    fn long_resume_is_offered_on_entry_not_on_every_rewind() {
        let db = TwilightDb::open_in_memory().unwrap();
        let service = BookmarksService::new(db);
        let mut entry = sample_entry("long", "C:/Music/long.wav");
        let key = identity::resolve(&service.db, &entry).unwrap();
        let state =
            |e: &QueueEntryView, pos| service.list_for_entry(Some(e), 1260., false, pos).unwrap();
        assert!(state(&entry, 0.).resume_offer.is_none());
        for position in [10., 1255., f64::NAN] {
            service
                .save_resume_boundary(&key, "long", position, 1260., false, 1000)
                .unwrap();
        }
        assert!(state(&entry, 0.).items.is_empty());
        service
            .save_resume_boundary(&key, "long", 185., 1260., false, 2000)
            .unwrap();
        let rev = service.revision();
        service
            .save_resume_boundary(&key, "long", 185., 1260., false, 20000)
            .unwrap();
        assert_eq!(service.revision(), rev);
        assert!(state(&entry, 0.).resume_offer.is_none());
        entry.entry_id = "second".into();
        let offer = state(&entry, 0.).resume_offer.unwrap();
        assert_eq!(state(&entry, 8.).resume_offer, Some(offer.clone()));
        service.dismiss_offer(Some("second"));
        assert!(state(&entry, 0.).resume_offer.is_none());
        entry.entry_id = "third".into();
        assert_eq!(
            state(&entry, 0.).resume_offer.unwrap().position_seconds,
            185.
        );
        service
            .remove_bookmark(&offer.bookmark_id, Some(&entry), 1260., false, 0.)
            .unwrap();
        assert!(state(&entry, 0.).resume_offer.is_none());
    }

    #[test]
    fn bookmarks_crud_rename_sort_and_per_track_cap() {
        let db = TwilightDb::open_in_memory().unwrap();
        let svc = BookmarksService::new(db);
        let entry = sample_entry("t-1", r"C:\Music\Symphony.flac");

        let s1 = svc
            .add_bookmark(
                &entry,
                120.5,
                3600.0,
                false,
                Some("第二乐章"),
                BookmarkKind::Manual,
                1000,
            )
            .unwrap();
        assert_eq!(s1.items.len(), 1);
        assert_eq!(s1.items[0].label, "第二乐章");

        let s2 = svc
            .add_bookmark(
                &entry,
                45.0,
                3600.0,
                false,
                None,
                BookmarkKind::Manual,
                1001,
            )
            .unwrap();
        assert_eq!(s2.items.len(), 2);
        // Sorted ascending by position_seconds
        assert_eq!(s2.items[0].position_seconds, 45.0);
        assert_eq!(s2.items[0].label, "0:45");
        assert_eq!(s2.items[1].position_seconds, 120.5);

        let id0 = s2.items[0].id.clone();
        let s3 = svc
            .rename_bookmark(&id0, "开场", Some(&entry), 3600.0, false, 10.0, 1002)
            .unwrap();
        assert_eq!(s3.items[0].label, "开场");
        assert_eq!(svc.bookmark_position(&id0, &entry).unwrap(), 45.0);

        // Cross-track bookmark lookup must return NotFound
        let other_entry = sample_entry("t-2", r"C:\Music\Concerto.flac");
        assert!(matches!(
            svc.bookmark_position(&id0, &other_entry),
            Err(CoreError::NotFound(_))
        ));

        // Legacy {"kind":"resume"} rows are replaced at a listening boundary.
        let other_key = identity::resolve(&svc.db, &other_entry).unwrap();
        svc.db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO bookmarks(id, track_id, title, position_sec, note, created_at, updated_at)
                     VALUES(?1, ?2, ?3, ?4, ?5, 500, 500)",
                    params![
                        "legacy-resume-1",
                        other_key,
                        "Legacy Resume",
                        150.0,
                        r#"{"kind":"resume"}"#
                    ],
                )?;
                Ok(())
            })
            .unwrap();
        svc.save_resume_boundary(
            &identity::resolve(&svc.db, &other_entry).unwrap(),
            &other_entry.track_id,
            420.0,
            3600.0,
            false,
            2000,
        )
        .unwrap();
        let other_state = svc
            .list_for_entry(Some(&other_entry), 3600.0, false, 0.0)
            .unwrap();
        let resume_items: Vec<_> = other_state
            .items
            .iter()
            .filter(|b| b.kind == BookmarkKind::Resume)
            .collect();
        assert_eq!(resume_items.len(), 1);
        assert_eq!(resume_items[0].position_seconds, 420.0);

        let s4 = svc
            .remove_bookmark(&id0, Some(&entry), 3600.0, false, 10.0)
            .unwrap();
        assert_eq!(s4.items.len(), 1);

        // Per-track cap (64)
        for i in 0..70 {
            svc.add_bookmark(
                &entry,
                100.0 + i as f64,
                3600.0,
                false,
                Some(&format!("B{i}")),
                BookmarkKind::Manual,
                2000 + i as i64,
            )
            .unwrap();
        }
        let final_state = svc
            .list_for_entry(Some(&entry), 3600.0, false, 10.0)
            .unwrap();
        assert_eq!(final_state.items.len(), MAX_BOOKMARKS_PER_TRACK);
    }
}
#[cfg(test)]
#[path = "bookmark_identity_tests.rs"]
mod original_keys;
