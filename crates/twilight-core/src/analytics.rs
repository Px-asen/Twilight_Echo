//! Lyrics resolution/sync controller (`LRC`, Enhanced Word-LRC, `YRC`, `QRC`, `AMLL TTML`,
//! manual overrides, `±120_000 ms` offsets, atomic `.lrc` saving) and SQLite-backed
//! listening analytics service (`listening_track_stats` & `listening_daily_stats`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::RwLock;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use twilight_db::TwilightDb;
use twilight_db::identity::normalize_logical_track_text;
use twilight_db::personal::{record_listening_event, upsert_lyrics_override};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_media::lyrics::{
    DEFAULT_LYRICS_MANAGEMENT, LyricLayerSourceSelection, LyricLine, LyricSource,
    LyricSourcePreference, LyricTrackOverride, LyricsManagementDocument, MAX_LYRIC_OFFSET_MS,
    MAX_MANAGED_LYRIC_TRACKS, ManagedLyricsProjection, ResolveLyricsInput, build_lyric_lines,
    effective_lyric_offset_seconds, is_valid_lyrics_management_document,
    load_local_companion_lyrics, load_local_lyrics, project_lyric_display, project_managed_lyrics,
    resolve_lyrics_with_sources, write_lyrics_atomically,
};

fn clamp_lyric_offset(value: i32) -> i32 {
    value.clamp(-MAX_LYRIC_OFFSET_MS, MAX_LYRIC_OFFSET_MS)
}

use crate::error::{CoreError, CoreResult};

/// Maximum JSON size accepted for `lyrics-management.json` (`8 MiB`).
pub const MAX_LYRICS_MANAGEMENT_BYTES: usize = 8 * 1024 * 1024;
const SECONDS_PER_DAY: i64 = 86_400;

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_iso_utc() -> String {
    let ms = now_epoch_ms().max(0);
    let secs = ms / 1000;
    let day_key = utc_day_key_from_epoch_ms(ms);
    let sec_of_day = secs.rem_euclid(SECONDS_PER_DAY);
    let h = sec_of_day / 3600;
    let m = (sec_of_day % 3600) / 60;
    let s = sec_of_day % 60;
    format!("{day_key}T{h:02}:{m:02}:{s:02}.{:03}Z", ms % 1000)
}

// =========================================================================
// 1. LyricsSessionController
// =========================================================================

/// Input context describing a track's local/online/provider lyric candidates.
#[derive(Debug, Clone, Default)]
pub struct TrackLyricsRequest {
    pub track_id: String,
    pub audio_path: Option<PathBuf>,
    pub amll_ttml: Option<String>,
    pub provider_lyrics: Option<String>,
    pub provider_word_lyrics: Option<String>,
    pub provider_translation: Option<String>,
    pub online_lyrics: Option<String>,
    pub online_translation: Option<String>,
}

/// Resolved & projected lyrics session ready for UI playback synchronization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTrackLyricsSession {
    pub track_id: String,
    pub lines: Vec<LyricLine>,
    pub original_source: Option<LyricSource>,
    pub translation_source: Option<LyricSource>,
    pub romanization_source: Option<LyricSource>,
    pub global_offset_ms: i32,
    pub track_offset_ms: i32,
    pub effective_offset_seconds: f64,
    pub timed: bool,
}

/// Active line & karaoke word synchronization cursor at a playback position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricsSyncFrame {
    pub effective_position_seconds: f64,
    pub active_line_index: Option<usize>,
    pub line_progress: f64,
    pub active_word_index: Option<usize>,
    pub word_progress: f64,
}

/// Thread-safe lyrics management controller persisting `lyrics-management.json` +
/// `lyrics_overrides` SQLite rows and resolving multi-layer synced lyrics.
pub struct LyricsSessionController {
    db: TwilightDb,
    file_path: PathBuf,
    management: RwLock<LyricsManagementDocument>,
}

impl LyricsSessionController {
    const JSON_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "lyrics-management.json",
        max_bytes: MAX_LYRICS_MANAGEMENT_BYTES,
    };

    /// Loads `lyrics-management.json` (recovering via `.bak` on corruption) or initializes defaults.
    pub fn load_or_default(db: TwilightDb, file_path: impl AsRef<Path>) -> CoreResult<Self> {
        let file_path = file_path.as_ref().to_path_buf();
        let mut doc = match load_json_file_with_backup::<LyricsManagementDocument, _>(
            &file_path,
            Self::JSON_OPTS,
            |v| is_valid_lyrics_management_document(v),
        )? {
            JsonFileLoadResult::Missing => (DEFAULT_LYRICS_MANAGEMENT)(),
            JsonFileLoadResult::Loaded(v) => v,
            JsonFileLoadResult::Recovered { value, .. } => value,
        };
        doc.global_offset_ms = clamp_lyric_offset(doc.global_offset_ms);
        for ov in doc.tracks.values_mut() {
            ov.offset_ms = clamp_lyric_offset(ov.offset_ms);
        }
        Ok(Self {
            db,
            file_path,
            management: RwLock::new(doc),
        })
    }

    /// Returns a cloned snapshot of current global/per-track lyrics preferences.
    pub fn snapshot_management(&self) -> LyricsManagementDocument {
        self.management.read().clone()
    }

    fn persist_doc(&self, doc: &LyricsManagementDocument) -> CoreResult<()> {
        write_json_value_atomic(&self.file_path, doc, Self::JSON_OPTS, |v| {
            is_valid_lyrics_management_document(v)
        })?;
        Ok(())
    }

    fn prune_tracks_if_needed(doc: &mut LyricsManagementDocument) {
        if doc.tracks.len() <= MAX_MANAGED_LYRIC_TRACKS {
            return;
        }
        let mut entries: Vec<(String, String)> = doc
            .tracks
            .iter()
            .map(|(k, v)| (k.clone(), v.updated_at.clone()))
            .collect();
        entries.sort_by(|a, b| a.1.cmp(&b.1));
        let excess = doc.tracks.len() - MAX_MANAGED_LYRIC_TRACKS;
        for (key, _) in entries.into_iter().take(excess) {
            doc.tracks.remove(&key);
        }
    }

    /// Updates global lyrics offset (`±120_000 ms`) and saves atomically.
    pub fn set_global_offset_ms(&self, offset_ms: i32) -> CoreResult<i32> {
        let clamped = clamp_lyric_offset(offset_ms);
        let doc = {
            let mut guard = self.management.write();
            guard.global_offset_ms = clamped;
            guard.clone()
        };
        self.persist_doc(&doc)?;
        Ok(clamped)
    }

    /// Updates layer visibility toggles (`original`, `translation`, `romanization`).
    pub fn set_display_layers(
        &self,
        show_original: bool,
        show_translation: bool,
        show_romanization: bool,
    ) -> CoreResult<LyricsManagementDocument> {
        let doc = {
            let mut guard = self.management.write();
            guard.show_original = show_original;
            guard.show_translation = show_translation;
            guard.show_romanization = show_romanization;
            guard.clone()
        };
        self.persist_doc(&doc)?;
        Ok(doc)
    }

    /// Sets per-track lyrics timing offset (`±120_000 ms`) in both JSON and `lyrics_overrides` SQLite.
    pub fn set_track_offset_ms(&self, track_id: &str, offset_ms: i32) -> CoreResult<i32> {
        let track_id = track_id.trim();
        if track_id.is_empty() {
            return Err(CoreError::invalid_arg("track_id cannot be empty"));
        }
        let clamped = clamp_lyric_offset(offset_ms);
        let (doc, inline_text) =
            {
                let mut guard = self.management.write();
                let entry = guard.tracks.entry(track_id.to_string()).or_insert_with(|| {
                    LyricTrackOverride {
                        offset_ms: 0,
                        source: LyricSourcePreference::Auto,
                        original_selection: None,
                        translation_selection: None,
                        romanization_selection: None,
                        original: None,
                        translation: None,
                        romanization: None,
                        updated_at: now_iso_utc(),
                    }
                });
                entry.offset_ms = clamped;
                entry.updated_at = now_iso_utc();
                let inline = entry.original.clone();
                Self::prune_tracks_if_needed(&mut guard);
                (guard.clone(), inline)
            };
        upsert_lyrics_override(
            &self.db,
            track_id,
            None,
            i64::from(clamped),
            "lrc",
            inline_text.as_deref(),
        )?;
        self.persist_doc(&doc)?;
        Ok(clamped)
    }

    /// Saves or updates a full per-track lyric override entry (manual lyrics, layer selections, offset).
    pub fn set_track_override(
        &self,
        track_id: &str,
        mut override_doc: LyricTrackOverride,
    ) -> CoreResult<()> {
        let track_id = track_id.trim();
        if track_id.is_empty() {
            return Err(CoreError::invalid_arg("track_id cannot be empty"));
        }
        override_doc.offset_ms = clamp_lyric_offset(override_doc.offset_ms);
        if override_doc.updated_at.trim().is_empty() {
            override_doc.updated_at = now_iso_utc();
        }
        let offset_ms = override_doc.offset_ms;
        let inline_text = override_doc.original.clone();
        let doc = {
            let mut guard = self.management.write();
            guard.tracks.insert(track_id.to_string(), override_doc);
            Self::prune_tracks_if_needed(&mut guard);
            guard.clone()
        };
        upsert_lyrics_override(
            &self.db,
            track_id,
            None,
            i64::from(offset_ms),
            "lrc",
            inline_text.as_deref(),
        )?;
        self.persist_doc(&doc)?;
        Ok(())
    }

    /// Writes validated `.lrc` content atomically to `lrc_path` (with `.bak` rollback safety) and
    /// records the sidecar link in `lyrics_overrides`.
    pub fn save_sidecar_lrc(
        &self,
        track_id: &str,
        lrc_path: &Path,
        contents: &str,
    ) -> CoreResult<PathBuf> {
        let saved = write_lyrics_atomically(lrc_path, contents)?;
        let track_offset = self
            .management
            .read()
            .tracks
            .get(track_id)
            .map(|t| t.offset_ms)
            .unwrap_or(0);
        if !track_id.trim().is_empty() {
            upsert_lyrics_override(
                &self.db,
                track_id,
                Some(&saved.file_path.to_string_lossy()),
                i64::from(track_offset),
                "lrc",
                None,
            )?;
        }
        Ok(saved.file_path)
    }

    /// Resolves local sidecar/embedded/AMLL/provider/online/manual lyrics into display-projected
    /// `LyricLine`s ready for synced rendering.
    pub fn resolve_track_lyrics(&self, req: &TrackLyricsRequest) -> ResolvedTrackLyricsSession {
        let mgmt = self.management.read().clone();
        let track_override = mgmt.tracks.get(&req.track_id);

        let local_lyrics = req.audio_path.as_deref().and_then(load_local_lyrics);
        let local_translation = req.audio_path.as_deref().and_then(|p| {
            load_local_companion_lyrics(p, "-trans")
                .or_else(|| load_local_companion_lyrics(p, ".trans"))
        });
        let local_romanization = req.audio_path.as_deref().and_then(|p| {
            load_local_companion_lyrics(p, "-rom")
                .or_else(|| load_local_companion_lyrics(p, ".rom"))
        });

        let auto_resolved = resolve_lyrics_with_sources(ResolveLyricsInput {
            original_selection: track_override
                .and_then(|ov| ov.original_selection)
                .filter(|sel| *sel != LyricLayerSourceSelection::Manual),
            translation_selection: track_override
                .and_then(|ov| ov.translation_selection)
                .filter(|sel| *sel != LyricLayerSourceSelection::Manual),
            romanization_selection: track_override
                .and_then(|ov| ov.romanization_selection)
                .filter(|sel| *sel != LyricLayerSourceSelection::Manual),
            local_lyrics,
            local_translation,
            local_romanization,
            amll_ttml: req.amll_ttml.clone(),
            provider_lyrics: req.provider_lyrics.clone(),
            provider_word_lyrics: req.provider_word_lyrics.clone(),
            provider_translation: req.provider_translation.clone(),
            online_lyrics: req.online_lyrics.clone(),
            online_translation: req.online_translation.clone(),
            ..Default::default()
        });

        let projected = project_managed_lyrics(
            ManagedLyricsProjection {
                original: auto_resolved.lyrics,
                translation: auto_resolved.translated_lyrics,
                romanization: auto_resolved.romanized_lyrics,
                original_source: auto_resolved.lyrics_source,
                translation_source: auto_resolved.translated_lyrics_source,
                romanization_source: auto_resolved.romanized_lyrics_source,
            },
            track_override,
        );

        let raw_lines = build_lyric_lines(
            projected.original.as_deref(),
            projected.translation.as_deref(),
            projected.romanization.as_deref(),
        );
        let lines: Vec<LyricLine> = raw_lines
            .iter()
            .map(|line| project_lyric_display(line, &mgmt))
            .collect();
        let timed = lines.iter().any(|l| l.timed);
        let track_offset_ms = track_override.map(|t| t.offset_ms).unwrap_or(0);
        let effective_offset_seconds =
            effective_lyric_offset_seconds(mgmt.global_offset_ms, track_offset_ms);

        ResolvedTrackLyricsSession {
            track_id: req.track_id.clone(),
            lines,
            original_source: projected.original_source,
            translation_source: projected.translation_source,
            romanization_source: projected.romanization_source,
            global_offset_ms: mgmt.global_offset_ms,
            track_offset_ms,
            effective_offset_seconds,
            timed,
        }
    }

    /// Reads an arbitrary companion/manual lyric file on disk with multi-encoding decoding (`UTF-8/UTF-16/GB18030/Shift-JIS`).
    pub fn read_lyrics_file(path: &Path) -> CoreResult<String> {
        let bytes = fs::read(path)?;
        let decoded = twilight_media::lyrics::decode_lyrics(&bytes)?;
        Ok(decoded.text)
    }

    /// Computes active line and word-level karaoke progress for `playback_position_seconds`.
    pub fn compute_sync_frame(
        session: &ResolvedTrackLyricsSession,
        playback_position_seconds: f64,
    ) -> LyricsSyncFrame {
        let eff = playback_position_seconds + session.effective_offset_seconds;
        if !session.timed || session.lines.is_empty() {
            return LyricsSyncFrame {
                effective_position_seconds: eff,
                active_line_index: None,
                line_progress: 0.0,
                active_word_index: None,
                word_progress: 0.0,
            };
        }

        let mut active_idx: Option<usize> = None;
        for (i, line) in session.lines.iter().enumerate() {
            if let Some(t) = line.time
                && t <= eff + 1e-6
            {
                active_idx = Some(i);
            }
        }

        let Some(idx) = active_idx else {
            return LyricsSyncFrame {
                effective_position_seconds: eff,
                active_line_index: None,
                line_progress: 0.0,
                active_word_index: None,
                word_progress: 0.0,
            };
        };

        let line = &session.lines[idx];
        let start = line.time.unwrap_or(0.0);
        let next_start = session
            .lines
            .get(idx + 1)
            .and_then(|l| l.time)
            .filter(|t| *t > start);
        let end = line
            .end_time
            .filter(|e| *e > start)
            .or(next_start)
            .unwrap_or(start + 5.0);
        let line_dur = (end - start).max(0.05);
        let line_progress = ((eff - start) / line_dur).clamp(0.0, 1.0);

        let mut active_word_index = None;
        let mut word_progress = 0.0;
        if let Some(words) = &line.words
            && !words.is_empty()
        {
            for (wi, w) in words.iter().enumerate() {
                if w.time <= eff + 1e-6 {
                    active_word_index = Some(wi);
                    let w_end = w
                        .end_time
                        .filter(|e| *e > w.time)
                        .or_else(|| words.get(wi + 1).map(|nw| nw.time))
                        .unwrap_or(end);
                    let w_dur = (w_end - w.time).max(0.02);
                    word_progress = ((eff - w.time) / w_dur).clamp(0.0, 1.0);
                }
            }
        }

        LyricsSyncFrame {
            effective_position_seconds: eff,
            active_line_index: Some(idx),
            line_progress,
            active_word_index,
            word_progress,
        }
    }
}

// =========================================================================
// 2. ListeningStatsService
// =========================================================================

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Validates a canonical `YYYY-MM-DD` calendar date string.
pub fn is_listening_stats_day(day: &str) -> bool {
    let bytes = day.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = day[0..4].parse::<i32>() else {
        return false;
    };
    let Ok(month) = day[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(dom) = day[8..10].parse::<u32>() else {
        return false;
    };
    (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&dom)
}

/// Converts UTC milliseconds since Unix epoch into a canonical `YYYY-MM-DD` string.
pub fn utc_day_key_from_epoch_ms(epoch_ms: i64) -> String {
    let z = epoch_ms.div_euclid(1000).div_euclid(SECONDS_PER_DAY) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

/// Converts a validated `YYYY-MM-DD` key into days since Unix epoch (`1970-01-01 = 0`).
pub fn epoch_days_from_day_key(day: &str) -> Option<i64> {
    if !is_listening_stats_day(day) {
        return None;
    }
    let y = day[0..4].parse::<i64>().ok()?;
    let m = day[5..7].parse::<i64>().ok()?;
    let d = day[8..10].parse::<i64>().ok()?;
    let y_adj = y - i64::from(m <= 2);
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Input event recorded by playback/analytics hooks.
#[derive(Debug, Clone)]
pub struct ListeningEventInput {
    pub stat_key: String,
    pub title: String,
    pub artist: String,
    pub day_key: Option<String>,
    pub delta_seconds: f64,
    pub delta_plays: i64,
    pub delta_skips: i64,
    pub delta_completions: i64,
    pub played_at_ms: Option<i64>,
    pub cover: Option<String>,
    pub cover_source: Option<String>,
}

/// Per-track aggregate statistics read from `listening_track_stats`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningTrackStatRecord {
    pub stat_key: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub cover_source: Option<String>,
    pub seconds: f64,
    pub plays: i64,
    pub skips: i64,
    pub completions: i64,
    pub first_played_at: i64,
    pub last_played_at: i64,
}

/// Aggregated artist statistics computed across `listening_track_stats`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningArtistStatRecord {
    pub id: String,
    pub name: String,
    pub seconds: f64,
    pub plays: i64,
    pub skips: i64,
    pub completions: i64,
    pub track_count: usize,
    pub last_played_at: i64,
    pub cover: Option<String>,
    pub cover_source: Option<String>,
}

/// Single day aggregate listening total (`YYYY-MM-DD`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningDayTotal {
    pub day_key: String,
    pub seconds: f64,
    pub plays: i64,
    pub skips: i64,
    pub completions: i64,
}

/// Period comparison direction matching `comparePeriods` in `listeningAnalyticsData.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PeriodTrendDirection {
    Up,
    Down,
    Same,
    New,
}

/// Multi-day period analytics summary + comparison against the immediately preceding window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningAnalyticsSummary {
    pub range_days: u32,
    pub total_seconds: f64,
    pub active_days: u32,
    pub average_seconds: f64,
    pub longest_streak: u32,
    pub best_day: Option<ListeningDayTotal>,
    pub previous_period_seconds: f64,
    pub delta_percent: Option<f64>,
    pub trend_direction: PeriodTrendDirection,
    pub days: Vec<ListeningDayTotal>,
}

/// SQLite-backed listening history & analytics query service.
#[derive(Clone)]
pub struct ListeningStatsService {
    db: TwilightDb,
}

impl ListeningStatsService {
    /// Creates a new [`ListeningStatsService`] backed by `db`.
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    /// Records listening progress, play start, skip, or completion into SQLite.
    pub fn record_event(&self, event: &ListeningEventInput) -> CoreResult<()> {
        let key = event.stat_key.trim();
        if key.is_empty() {
            return Err(CoreError::invalid_arg("stat_key cannot be empty"));
        }
        let played_at = event.played_at_ms.unwrap_or_else(now_epoch_ms);
        let day = match &event.day_key {
            Some(d) => {
                if !is_listening_stats_day(d) {
                    return Err(CoreError::invalid_arg(format!(
                        "invalid listening stats day_key: {d}"
                    )));
                }
                d.clone()
            }
            None => utc_day_key_from_epoch_ms(played_at),
        };
        record_listening_event(
            &self.db,
            key,
            event.title.trim(),
            event.artist.trim(),
            &day,
            event.delta_seconds,
            event.delta_plays,
            event.delta_skips,
            event.delta_completions,
            played_at,
            event.cover.as_deref(),
            event.cover_source.as_deref(),
        )?;
        Ok(())
    }

    fn query_tracks(
        &self,
        order_clause: &str,
        limit: usize,
    ) -> CoreResult<Vec<ListeningTrackStatRecord>> {
        let limit = limit.clamp(1, 5_000) as i64;
        let sql = format!(
            "SELECT stat_key, title, artist, cover, cover_source, seconds, plays, skips, completions, first_played_at, last_played_at
             FROM listening_track_stats
             ORDER BY {order_clause}
             LIMIT ?1"
        );
        self.db
            .read(|conn| {
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params![limit], |r| {
                    Ok(ListeningTrackStatRecord {
                        stat_key: r.get(0)?,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                        cover: r.get(3)?,
                        cover_source: r.get(4)?,
                        seconds: r.get(5)?,
                        plays: r.get(6)?,
                        skips: r.get(7)?,
                        completions: r.get(8)?,
                        first_played_at: r.get(9)?,
                        last_played_at: r.get(10)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .map_err(Into::into)
    }

    /// Returns recently played tracks ordered by `last_played_at DESC`.
    pub fn recent_tracks(&self, limit: usize) -> CoreResult<Vec<ListeningTrackStatRecord>> {
        self.query_tracks("last_played_at DESC, updated_at DESC", limit)
    }

    /// Returns top tracks ordered by accumulated listening time (`seconds DESC, plays DESC`).
    pub fn top_tracks(&self, limit: usize) -> CoreResult<Vec<ListeningTrackStatRecord>> {
        self.query_tracks("seconds DESC, plays DESC, last_played_at DESC", limit)
    }

    /// Returns top tracks ordered by play count (`plays DESC, seconds DESC`).
    pub fn most_played_tracks(&self, limit: usize) -> CoreResult<Vec<ListeningTrackStatRecord>> {
        self.query_tracks("plays DESC, seconds DESC, last_played_at DESC", limit)
    }

    /// Aggregates listening metrics per normalized artist key, returning top `limit` artists.
    pub fn top_artists(&self, limit: usize) -> CoreResult<Vec<ListeningArtistStatRecord>> {
        let tracks = self.query_tracks("seconds DESC, plays DESC", 5_000)?;
        let mut by_key: HashMap<String, ListeningArtistStatRecord> = HashMap::new();
        for t in tracks {
            let display = if t.artist.trim().is_empty() {
                "未知艺术家"
            } else {
                t.artist.trim()
            };
            let key = normalize_logical_track_text(Some(display));
            let key = if key.is_empty() {
                display.to_ascii_lowercase()
            } else {
                key
            };
            let entry = by_key
                .entry(key.clone())
                .or_insert_with(|| ListeningArtistStatRecord {
                    id: key,
                    name: display.to_string(),
                    seconds: 0.0,
                    plays: 0,
                    skips: 0,
                    completions: 0,
                    track_count: 0,
                    last_played_at: 0,
                    cover: None,
                    cover_source: None,
                });
            entry.seconds += t.seconds.max(0.0);
            entry.plays += t.plays.max(0);
            entry.skips += t.skips.max(0);
            entry.completions += t.completions.max(0);
            entry.track_count += 1;
            if t.last_played_at >= entry.last_played_at {
                entry.last_played_at = t.last_played_at;
                if entry.cover.is_none() {
                    entry.cover = t.cover.clone();
                    entry.cover_source = t.cover_source.clone();
                }
            }
        }
        let mut list: Vec<ListeningArtistStatRecord> = by_key.into_values().collect();
        list.sort_by(|a, b| {
            b.seconds
                .partial_cmp(&a.seconds)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.plays.cmp(&a.plays))
                .then_with(|| b.last_played_at.cmp(&a.last_played_at))
        });
        list.truncate(limit);
        Ok(list)
    }

    /// Returns per-day aggregated listening totals within `[start_day, end_day]` inclusive.
    pub fn daily_series(
        &self,
        start_day: &str,
        end_day: &str,
    ) -> CoreResult<Vec<ListeningDayTotal>> {
        if !is_listening_stats_day(start_day) || !is_listening_stats_day(end_day) {
            return Err(CoreError::invalid_arg(
                "start_day/end_day must be YYYY-MM-DD",
            ));
        }
        self.db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT day_key, COALESCE(SUM(seconds), 0.0), COALESCE(SUM(plays), 0), COALESCE(SUM(skips), 0), COALESCE(SUM(completions), 0)
                     FROM listening_daily_stats
                     WHERE day_key >= ?1 AND day_key <= ?2
                     GROUP BY day_key
                     ORDER BY day_key ASC",
                )?;
                let rows = stmt.query_map(params![start_day, end_day], |r| {
                    Ok(ListeningDayTotal {
                        day_key: r.get(0)?,
                        seconds: r.get(1)?,
                        plays: r.get(2)?,
                        skips: r.get(3)?,
                        completions: r.get(4)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .map_err(Into::into)
    }

    /// Computes a `range_days` (e.g. `7`, `30`, `90`, `365`) summary ending on `anchor_day`
    /// with streak calculation and period-over-period delta against the preceding `range_days` window.
    pub fn analytics_summary(
        &self,
        anchor_day: &str,
        range_days: u32,
    ) -> CoreResult<ListeningAnalyticsSummary> {
        let anchor_epoch = epoch_days_from_day_key(anchor_day)
            .ok_or_else(|| CoreError::invalid_arg(format!("invalid anchor_day: {anchor_day}")))?;
        let count = range_days.clamp(1, 366);
        let current_start_epoch = anchor_epoch - i64::from(count - 1);
        let prev_start_epoch = current_start_epoch - i64::from(count);
        let prev_start_day = utc_day_key_from_epoch_ms(prev_start_epoch * SECONDS_PER_DAY * 1000);
        let rows = self.daily_series(&prev_start_day, anchor_day)?;
        let by_day: HashMap<String, ListeningDayTotal> =
            rows.into_iter().map(|r| (r.day_key.clone(), r)).collect();

        let mut prev_seconds = 0.0;
        for offset in 0..i64::from(count) {
            let k = utc_day_key_from_epoch_ms((prev_start_epoch + offset) * SECONDS_PER_DAY * 1000);
            if let Some(d) = by_day.get(&k) {
                prev_seconds += d.seconds.max(0.0);
            }
        }

        let mut days = Vec::with_capacity(count as usize);
        let mut total_seconds = 0.0;
        let mut active_days = 0u32;
        let mut longest_streak = 0u32;
        let mut streak = 0u32;
        let mut best_day: Option<ListeningDayTotal> = None;

        for offset in 0..i64::from(count) {
            let k =
                utc_day_key_from_epoch_ms((current_start_epoch + offset) * SECONDS_PER_DAY * 1000);
            let entry = by_day.get(&k).cloned().unwrap_or(ListeningDayTotal {
                day_key: k,
                seconds: 0.0,
                plays: 0,
                skips: 0,
                completions: 0,
            });
            total_seconds += entry.seconds.max(0.0);
            if entry.seconds > 0.0 {
                active_days += 1;
                streak += 1;
                longest_streak = longest_streak.max(streak);
                if best_day.as_ref().is_none_or(|b| entry.seconds > b.seconds) {
                    best_day = Some(entry.clone());
                }
            } else {
                streak = 0;
            }
            days.push(entry);
        }

        let (delta_percent, trend_direction) = if prev_seconds == 0.0 {
            if total_seconds > 0.0 {
                (None, PeriodTrendDirection::New)
            } else {
                (Some(0.0), PeriodTrendDirection::Same)
            }
        } else {
            let dir = if (total_seconds - prev_seconds).abs() < 1e-6 {
                PeriodTrendDirection::Same
            } else if total_seconds > prev_seconds {
                PeriodTrendDirection::Up
            } else {
                PeriodTrendDirection::Down
            };
            (
                Some(((total_seconds - prev_seconds) / prev_seconds) * 100.0),
                dir,
            )
        };

        Ok(ListeningAnalyticsSummary {
            range_days: count,
            total_seconds,
            active_days,
            average_seconds: total_seconds / f64::from(count),
            longest_streak,
            best_day,
            previous_period_seconds: prev_seconds,
            delta_percent,
            trend_direction,
            days,
        })
    }

    /// Deletes daily stats in `[start_day, end_day]` (or all when both `None`) and reconciles
    /// `listening_track_stats` totals so rankings match remaining history.
    pub fn clear_range(&self, start_day: Option<&str>, end_day: Option<&str>) -> CoreResult<usize> {
        if let Some(s) = start_day
            && !is_listening_stats_day(s)
        {
            return Err(CoreError::invalid_arg(format!("invalid start_day: {s}")));
        }
        if let Some(e) = end_day
            && !is_listening_stats_day(e)
        {
            return Err(CoreError::invalid_arg(format!("invalid end_day: {e}")));
        }
        self.db
            .write(|tx| {
                let deleted = match (start_day, end_day) {
                    (None, None) => {
                        let d = tx.execute("DELETE FROM listening_daily_stats", [])?;
                        tx.execute("DELETE FROM listening_track_stats", [])?;
                        d
                    }
                    (Some(s), Some(e)) => tx.execute(
                        "DELETE FROM listening_daily_stats WHERE day_key >= ?1 AND day_key <= ?2",
                        params![s, e],
                    )?,
                    (Some(s), None) => tx.execute(
                        "DELETE FROM listening_daily_stats WHERE day_key >= ?1",
                        params![s],
                    )?,
                    (None, Some(e)) => tx.execute(
                        "DELETE FROM listening_daily_stats WHERE day_key <= ?1",
                        params![e],
                    )?,
                };

                if start_day.is_some() || end_day.is_some() {
                    tx.execute(
                        "UPDATE listening_track_stats
                         SET seconds = COALESCE((SELECT SUM(d.seconds) FROM listening_daily_stats d WHERE d.stat_key = listening_track_stats.stat_key), 0.0),
                             plays = COALESCE((SELECT SUM(d.plays) FROM listening_daily_stats d WHERE d.stat_key = listening_track_stats.stat_key), 0),
                             skips = COALESCE((SELECT SUM(d.skips) FROM listening_daily_stats d WHERE d.stat_key = listening_track_stats.stat_key), 0),
                             completions = COALESCE((SELECT SUM(d.completions) FROM listening_daily_stats d WHERE d.stat_key = listening_track_stats.stat_key), 0)",
                        [],
                    )?;
                    tx.execute(
                        "DELETE FROM listening_track_stats
                         WHERE NOT EXISTS (
                             SELECT 1 FROM listening_daily_stats d WHERE d.stat_key = listening_track_stats.stat_key
                         )",
                        [],
                    )?;
                }
                Ok(deleted)
            })
            .map_err(Into::into)
    }
}
