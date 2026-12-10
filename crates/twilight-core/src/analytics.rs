//! Lyrics resolution/sync controller (`LRC`, Enhanced Word-LRC, `YRC`, `QRC`, `AMLL TTML`,
//! manual overrides, `±120_000 ms` offsets, atomic `.lrc` saving) and SQLite-backed
//! listening analytics service (`listening_track_stats` & `listening_daily_stats`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::RwLock;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use twilight_db::TwilightDb;
use twilight_db::identity::normalize_logical_track_text;
pub use twilight_db::personal::ListeningClearPreview;
use twilight_db::personal::{
    preview_listening_stats_clear, record_listening_event, update_listening_track_metadata,
    upsert_lyrics_override,
};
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
    #[serde(default)]
    pub is_ttml: bool,
    #[serde(default)]
    pub raw: ManagedLyricsProjection,
    pub original_source: Option<LyricSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_source: Option<twilight_media::lyrics::ResolvedLyricsFailure>,
    pub translation_source: Option<LyricSource>,
    pub romanization_source: Option<LyricSource>,
    pub global_offset_ms: i32,
    pub track_offset_ms: i32,
    pub effective_offset_seconds: f64,
    pub timed: bool,
}

pub(crate) struct PreparedLyrics {
    pub(crate) id: String,
    pub(crate) input: ResolveLyricsInput,
    flags: LyricsManagementDocument,
    pub(crate) ov: Option<LyricTrackOverride>,
}
impl PreparedLyrics {
    pub(crate) fn manual_only(&self) -> bool {
        self.ov
            .as_ref()
            .is_some_and(|o| o.source == LyricSourcePreference::Manual)
    }
    pub(crate) fn finish(self) -> ResolvedTrackLyricsSession {
        let auto_resolved = resolve_lyrics_with_sources(self.input);
        let projected = project_managed_lyrics(
            ManagedLyricsProjection {
                original: auto_resolved.lyrics,
                translation: auto_resolved.translated_lyrics,
                romanization: auto_resolved.romanized_lyrics,
                original_source: auto_resolved.lyrics_source,
                translation_source: auto_resolved.translated_lyrics_source,
                romanization_source: auto_resolved.romanized_lyrics_source,
            },
            self.ov.as_ref(),
        );

        let raw_lines = build_lyric_lines(
            projected.original.as_deref(),
            projected.translation.as_deref(),
            projected.romanization.as_deref(),
        );
        let lines: Vec<LyricLine> = raw_lines
            .iter()
            .map(|line| project_lyric_display(line, &self.flags))
            .collect();
        let timed = lines.iter().any(|l| l.timed);
        let track_offset_ms = self.ov.as_ref().map(|t| t.offset_ms).unwrap_or(0);
        let effective_offset_seconds =
            effective_lyric_offset_seconds(self.flags.global_offset_ms, track_offset_ms);

        ResolvedTrackLyricsSession {
            track_id: self.id,
            lines,
            is_ttml: projected.original.as_deref().is_some_and(|s| {
                let start = s.trim_start().as_bytes();
                start
                    .get(..3)
                    .is_some_and(|p| p.eq_ignore_ascii_case(b"<tt"))
                    && start
                        .get(3)
                        .is_some_and(|c| c.is_ascii_whitespace() || *c == b'>')
            }),
            failed_source: if [
                &projected.original,
                &projected.translation,
                &projected.romanization,
            ]
            .iter()
            .any(|x| x.as_ref().is_some_and(|t| !t.trim().is_empty()))
            {
                None
            } else {
                auto_resolved.failure
            },
            original_source: projected.original_source,
            translation_source: projected.translation_source,
            romanization_source: projected.romanization_source,
            global_offset_ms: self.flags.global_offset_ms,
            track_offset_ms,
            raw: projected,
            effective_offset_seconds,
            timed,
        }
    }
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
    settings: std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
}

impl LyricsSessionController {
    const JSON_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "lyrics-management.json",
        max_bytes: MAX_LYRICS_MANAGEMENT_BYTES,
    };

    /// Attaches `SettingsStore` so user-facing error messages follow the active locale.
    pub fn attach_settings(&self, settings: &std::sync::Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(std::sync::Arc::downgrade(settings));
    }

    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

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
            settings: std::sync::OnceLock::new(),
        })
    }

    /// Read display flags without cloning the potentially large per-track documents.
    pub fn display_preferences(&self) -> (bool, bool) {
        let document = self.management.read();
        (document.show_translation, document.show_romanization)
    }

    /// A panel only needs the active track, not every stored lyric in the library.
    pub fn track_preferences(&self, id: &str) -> (Option<LyricTrackOverride>, [bool; 3], i32) {
        let m = self.management.read();
        (
            m.tracks.get(id).cloned(),
            [m.show_original, m.show_translation, m.show_romanization],
            m.global_offset_ms,
        )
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
        let mut guard = self.management.write();
        let mut doc = guard.clone();
        doc.global_offset_ms = clamped;
        self.persist_doc(&doc)?;
        *guard = doc;
        Ok(clamped)
    }

    /// Updates layer visibility toggles (`original`, `translation`, `romanization`).
    pub fn set_display_layers(
        &self,
        show_original: bool,
        show_translation: bool,
        show_romanization: bool,
    ) -> CoreResult<LyricsManagementDocument> {
        let mut guard = self.management.write();
        let mut doc = guard.clone();
        doc.show_original = show_original;
        doc.show_translation = show_translation;
        doc.show_romanization = show_romanization;
        self.persist_doc(&doc)?;
        *guard = doc.clone();
        Ok(doc)
    }

    pub fn toggle_display_layer(&self, index: usize) -> CoreResult<()> {
        let mut guard = self.management.write();
        let mut doc = guard.clone();
        let flag = match index {
            0 => &mut doc.show_original,
            1 => &mut doc.show_translation,
            2 => &mut doc.show_romanization,
            _ => return Err(CoreError::invalid_arg("unknown lyric layer")),
        };
        *flag = !*flag;
        self.persist_doc(&doc)?;
        *guard = doc;
        Ok(())
    }

    /// Sets per-track lyrics timing offset (`±120_000 ms`) in both JSON and `lyrics_overrides` SQLite.
    pub fn set_track_offset_ms(&self, track_id: &str, offset_ms: i32) -> CoreResult<i32> {
        let track_id = track_id.trim();
        if track_id.is_empty() {
            return Err(CoreError::invalid_arg("track_id cannot be empty"));
        }
        let clamped = clamp_lyric_offset(offset_ms);
        let mut guard = self.management.write();
        let mut next = guard.tracks.get(track_id).cloned().unwrap_or_default();
        next.offset_ms = clamped;
        next.updated_at = now_iso_utc();
        self.write_override(&mut guard, track_id, next)?;
        Ok(clamped)
    }

    /// Saves or updates a full per-track lyric override entry (manual lyrics, layer selections, offset).
    pub fn set_track_override(
        &self,
        track_id: &str,
        override_doc: LyricTrackOverride,
    ) -> CoreResult<()> {
        self.commit_override(track_id, None, override_doc)
    }

    pub fn edit_track_lyrics(
        &self,
        track_id: &str,
        expected: Option<&LyricTrackOverride>,
        mut next: LyricTrackOverride,
    ) -> CoreResult<()> {
        next.updated_at = now_iso_utc();
        self.commit_override(track_id, Some(expected), next)
    }
    fn commit_override(
        &self,
        track_id: &str,
        expected: Option<Option<&LyricTrackOverride>>,
        next: LyricTrackOverride,
    ) -> CoreResult<()> {
        let track_id = track_id.trim();
        if track_id.is_empty() {
            return Err(CoreError::invalid_arg("track_id cannot be empty"));
        }
        let locale = self.resolved_locale();
        let mut guard = self.management.write();
        if expected.is_some_and(|old| guard.tracks.get(track_id) != old) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "本曲歌词已更改，请撤销草稿后重新编辑",
                "Lyrics for this track have changed; discard your draft and edit again",
            )));
        }
        self.write_override(&mut guard, track_id, next)
    }
    fn write_override(
        &self,
        guard: &mut LyricsManagementDocument,
        track_id: &str,
        mut next: LyricTrackOverride,
    ) -> CoreResult<()> {
        next.offset_ms = clamp_lyric_offset(next.offset_ms);
        if next.updated_at.trim().is_empty() {
            next.updated_at = now_iso_utc();
        }
        let mut doc = guard.clone();
        doc.tracks.insert(track_id.to_string(), next.clone());
        Self::prune_tracks_if_needed(&mut doc);
        if !is_valid_lyrics_management_document(&doc) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.resolved_locale(),
                "歌词内容超出管理文档限制",
                "Lyrics content exceeds management document limit",
            )));
        }
        self.persist_doc(&doc)?;
        if let Err(err) = twilight_db::personal::update_managed_lyrics(
            &self.db, track_id, i64::from(next.offset_ms), next.original.as_deref(),
        ) {
            self.persist_doc(guard)?;
            return Err(err.into());
        }
        *guard = doc;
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
        self.prepare_track_lyrics(req, None).finish()
    }
    /// Read companions once per resolution, outside the desktop event loop.
    pub(crate) fn prepare_track_lyrics(
        &self,
        req: &TrackLyricsRequest,
        track: Option<&serde_json::Value>,
    ) -> PreparedLyrics {
        let (mgmt, ov) = {
            let live = self.management.read();
            let mut flags = twilight_media::lyrics::resolver::default_lyrics_management();
            flags.global_offset_ms = live.global_offset_ms;
            flags.show_original = live.show_original;
            flags.show_translation = live.show_translation;
            flags.show_romanization = live.show_romanization;
            (flags, live.tracks.get(&req.track_id).cloned())
        };
        use LyricLayerSourceSelection as S;
        let selection = |explicit: Option<S>| {
            explicit.filter(|s| *s != S::Automatic).unwrap_or_else(|| {
                match ov.as_ref().map(|v| v.source) {
                    Some(LyricSourcePreference::Local) => S::Local,
                    Some(LyricSourcePreference::Provider) => S::Provider,
                    Some(LyricSourcePreference::Amll) => S::Amll,
                    _ => S::Automatic,
                }
            })
        };
        let field = |key: &str| {
            track
                .and_then(|v| v.get(key)?.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let src = |key: &str| {
            track
                .and_then(|v| serde_json::from_value::<LyricSource>(v.get(key)?.clone()).ok())
                .or(Some(
                    if track.is_some_and(|t| {
                        t["source"] == "ncm"
                            || t["id"].as_str().is_some_and(|id| id.starts_with("ncm:"))
                    }) {
                        LyricSource::Provider
                    } else {
                        LyricSource::Embedded
                    },
                ))
        };
        let local_lyrics = req.audio_path.as_deref().and_then(load_local_lyrics);
        let local_translation = req.audio_path.as_deref().and_then(|p| {
            load_local_companion_lyrics(p, "_trans")
                .or_else(|| load_local_companion_lyrics(p, "-trans"))
                .or_else(|| load_local_companion_lyrics(p, ".trans"))
        });
        let local_romanization = req.audio_path.as_deref().and_then(|p| {
            load_local_companion_lyrics(p, "_roma")
                .or_else(|| load_local_companion_lyrics(p, "-rom"))
                .or_else(|| load_local_companion_lyrics(p, ".rom"))
        });

        let input = ResolveLyricsInput {
            original_selection: Some(selection(ov.as_ref().and_then(|o| o.original_selection))),
            translation_selection: Some(selection(
                ov.as_ref().and_then(|o| o.translation_selection),
            )),
            romanization_selection: Some(selection(
                ov.as_ref().and_then(|o| o.romanization_selection),
            )),
            existing_lyrics: field("lyrics"),
            existing_lyrics_source: src("lyricsSource"),
            existing_translation: field("translatedLyrics"),
            existing_translation_source: src("translatedLyricsSource"),
            existing_romanization: field("romanizedLyrics"),
            existing_romanization_source: src("romanizedLyricsSource"),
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
        };
        PreparedLyrics {
            id: req.track_id.clone(),
            flags: mgmt,
            ov,
            input,
        }
    }

    /// Reads an arbitrary companion/manual lyric file on disk with multi-encoding decoding (`UTF-8/UTF-16/GB18030/Shift-JIS`).
    pub fn read_lyrics_file(path: &Path) -> CoreResult<String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(twilight_media::lyrics::encoding::MAX_LYRICS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatBreakdownItem {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecordedStatsSummary {
    pub seconds: f64,
    pub plays: i64,
    pub track_count: usize,
    pub formats: Vec<FormatBreakdownItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningTrackProjection {
    pub record: ListeningTrackStatRecord,
    pub resolved_track_id: Option<String>,
    pub source: String,
    pub duration_sec: f64,
    pub format: String,
    pub snapshot_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningArtistProjection {
    pub record: ListeningArtistStatRecord,
    pub local_artist_key: Option<String>,
    pub provider_id: Option<String>,
}

/// SQLite-backed listening history & analytics query service.
#[derive(Clone)]
pub struct ListeningStatsService {
    db: TwilightDb,
    settings: std::sync::Arc<std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>>,
}

impl ListeningStatsService {
    /// Creates a new [`ListeningStatsService`] backed by `db`.
    pub fn new(db: TwilightDb) -> Self {
        Self {
            db,
            settings: std::sync::Arc::new(std::sync::OnceLock::new()),
        }
    }

    /// Attaches `SettingsStore` so fallback labels follow the active locale.
    pub fn attach_settings(&self, settings: &std::sync::Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(std::sync::Arc::downgrade(settings));
    }

    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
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
        let limit = limit.clamp(1, 10_000) as i64;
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
        self.top_artists_for(limit, self.resolved_locale())
    }

    /// Locale-aware variant of [`Self::top_artists`].
    pub fn top_artists_for(
        &self,
        limit: usize,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Vec<ListeningArtistStatRecord>> {
        let tracks = self.query_tracks("seconds DESC, plays DESC", 5_000)?;
        let mut by_key: HashMap<String, ListeningArtistStatRecord> = HashMap::new();
        let unknown_artist = crate::i18n::pick(locale, "未知艺术家", "Unknown Artist");
        for t in tracks {
            let display = if t.artist.trim().is_empty() {
                unknown_artist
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

    /// Deletes daily stats in `[start_day, end_day]` (or all when both `None`) and subtracts
    /// only the deleted daily deltas from `listening_track_stats`, preserving undated totals.
    pub fn clear_range(&self, start_day: Option<&str>, end_day: Option<&str>) -> CoreResult<usize> {
        self.clear_range_guarded(start_day, end_day, None)
    }

    /// Reject a stale preview in the same immediate transaction as the deletion.
    pub fn clear_range_guarded(&self, start_day: Option<&str>, end_day: Option<&str>, revision: Option<i64>) -> CoreResult<usize> {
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
        if let (Some(s), Some(e)) = (start_day, end_day)
            && s > e
        {
            return Err(CoreError::invalid_arg(format!(
                "invalid clear range: start_day ({s}) > end_day ({e})"
            )));
        }
        self.db
            .write(|tx| {
                if let Some(expected) = revision {
                    let actual = tx.query_row("SELECT revision FROM browse_revisions WHERE scope='statistics'", [], |r| r.get(0))?;
                    if actual != expected { return Err(twilight_db::DbError::StaleRevision {expected, actual}); }
                }
                if start_day.is_none() && end_day.is_none() {
                    let deleted = tx.execute("DELETE FROM listening_daily_stats", [])?;
                    tx.execute("DELETE FROM listening_track_stats", [])?;
                    return Ok(deleted);
                }

                let (deltas, deleted) = match (start_day, end_day) {
                    (Some(s), Some(e)) => {
                        let mut stmt = tx.prepare(
                            "SELECT stat_key,
                                    COALESCE(SUM(seconds), 0.0),
                                    COALESCE(SUM(plays), 0),
                                    COALESCE(SUM(skips), 0),
                                    COALESCE(SUM(completions), 0)
                             FROM listening_daily_stats
                             WHERE day_key >= ?1 AND day_key <= ?2
                             GROUP BY stat_key",
                        )?;
                        let deltas = stmt
                            .query_map(params![s, e], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, f64>(1)?,
                                    r.get::<_, i64>(2)?,
                                    r.get::<_, i64>(3)?,
                                    r.get::<_, i64>(4)?,
                                ))
                            })?
                            .collect::<Result<Vec<_>, _>>()?;
                        let deleted = tx.execute(
                            "DELETE FROM listening_daily_stats WHERE day_key >= ?1 AND day_key <= ?2",
                            params![s, e],
                        )?;
                        (deltas, deleted)
                    }
                    (Some(s), None) => {
                        let mut stmt = tx.prepare(
                            "SELECT stat_key,
                                    COALESCE(SUM(seconds), 0.0),
                                    COALESCE(SUM(plays), 0),
                                    COALESCE(SUM(skips), 0),
                                    COALESCE(SUM(completions), 0)
                             FROM listening_daily_stats
                             WHERE day_key >= ?1
                             GROUP BY stat_key",
                        )?;
                        let deltas = stmt
                            .query_map(params![s], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, f64>(1)?,
                                    r.get::<_, i64>(2)?,
                                    r.get::<_, i64>(3)?,
                                    r.get::<_, i64>(4)?,
                                ))
                            })?
                            .collect::<Result<Vec<_>, _>>()?;
                        let deleted = tx.execute(
                            "DELETE FROM listening_daily_stats WHERE day_key >= ?1",
                            params![s],
                        )?;
                        (deltas, deleted)
                    }
                    (None, Some(e)) => {
                        let mut stmt = tx.prepare(
                            "SELECT stat_key,
                                    COALESCE(SUM(seconds), 0.0),
                                    COALESCE(SUM(plays), 0),
                                    COALESCE(SUM(skips), 0),
                                    COALESCE(SUM(completions), 0)
                             FROM listening_daily_stats
                             WHERE day_key <= ?1
                             GROUP BY stat_key",
                        )?;
                        let deltas = stmt
                            .query_map(params![e], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, f64>(1)?,
                                    r.get::<_, i64>(2)?,
                                    r.get::<_, i64>(3)?,
                                    r.get::<_, i64>(4)?,
                                ))
                            })?
                            .collect::<Result<Vec<_>, _>>()?;
                        let deleted = tx.execute(
                            "DELETE FROM listening_daily_stats WHERE day_key <= ?1",
                            params![e],
                        )?;
                        (deltas, deleted)
                    }
                    (None, None) => unreachable!(),
                };

                for (stat_key, d_sec, d_plays, d_skips, d_comp) in deltas {
                    tx.execute(
                        "UPDATE listening_track_stats
                         SET seconds = CASE WHEN seconds - ?1 <= 1e-6 THEN 0.0 ELSE MAX(0.0, seconds - ?1) END,
                             plays = MAX(0, plays - ?2),
                             skips = MAX(0, skips - ?3),
                             completions = MAX(0, completions - ?4)
                         WHERE stat_key = ?5",
                        params![
                            d_sec.max(0.0),
                            d_plays.max(0),
                            d_skips.max(0),
                            d_comp.max(0),
                            stat_key,
                        ],
                    )?;
                    tx.execute(
                        "DELETE FROM listening_track_stats
                         WHERE stat_key = ?1
                           AND seconds <= 1e-6
                           AND plays <= 0
                           AND skips <= 0
                           AND completions <= 0",
                        params![stat_key],
                    )?;
                }
                Ok(deleted)
            })
            .map_err(Into::into)
    }

    /// Records a playback event and merges source IDs, snapshot metadata, and local play counts.
    pub fn record_playback_event(
        &self,
        event: &ListeningEventInput,
        source: &str,
        track_id: &str,
        snapshot_json: Option<&str>,
    ) -> CoreResult<()> {
        self.record_event(event)?;
        let played_at = event.played_at_ms.unwrap_or_else(now_epoch_ms);
        update_listening_track_metadata(
            &self.db,
            event.stat_key.trim(),
            source,
            track_id,
            snapshot_json,
            event.delta_plays,
            played_at,
        )?;
        Ok(())
    }

    /// Previews affected day count, listening seconds, and tracks for clearing stats.
    pub fn preview_clear(
        &self,
        start_day: Option<&str>,
        end_day: Option<&str>,
    ) -> CoreResult<ListeningClearPreview> {
        Ok(preview_listening_stats_clear(&self.db, start_day, end_day)?)
    }

    /// Summarizes all-history listening seconds, plays, distinct tracks, and 6-bucket format breakdown.
    pub fn recorded_summary(&self) -> CoreResult<RecordedStatsSummary> {
        self.recorded_summary_for(self.resolved_locale())
    }

    /// Locale-aware variant of [`Self::recorded_summary`].
    pub fn recorded_summary_for(
        &self,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<RecordedStatsSummary> {
        self.db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT stat_key, seconds, plays, source_ids_json, track_snapshot_json
                     FROM listening_track_stats
                     WHERE seconds > 0.0 OR plays > 0",
                )?;
                let mut seconds = 0.0f64;
                let mut plays = 0i64;
                let mut track_count = 0usize;
                let mut counts: HashMap<String, usize> = HashMap::new();

                for row in stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                })? {
                    let (stat_key, sec, pl, source_ids_json, snap_json) = row?;
                    let sec = if sec.is_finite() && sec > 0.0 { sec } else { 0.0 };
                    let pl = pl.max(0);
                    if sec == 0.0 && pl == 0 {
                        continue;
                    }
                    seconds += sec;
                    plays += pl;
                    track_count += 1;

                    let mut fmt_opt: Option<String> = snap_json
                        .as_deref()
                        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                        .and_then(|v| {
                            v.get("format")
                                .or_else(|| v.get("codec"))
                                .and_then(|s| s.as_str())
                                .map(|s| s.trim().to_ascii_uppercase())
                        })
                        .filter(|s| !s.is_empty());

                    if fmt_opt.is_none() {
                        let candidate_id = extract_candidate_track_id(
                            snap_json.as_deref(),
                            &source_ids_json,
                        );
                        if let Some(tid) = candidate_id {
                            fmt_opt = conn
                                .query_row(
                                    "SELECT codec FROM tracks WHERE id = ?1 LIMIT 1",
                                    params![tid],
                                    |r| r.get::<_, String>(0),
                                )
                                .optional()?
                                .map(|s| s.trim().to_ascii_uppercase())
                                .filter(|s| !s.is_empty());
                        } else {
                            fmt_opt = conn
                                .query_row(
                                    "SELECT codec FROM tracks WHERE logical_track_key = ?1 LIMIT 1",
                                    params![stat_key],
                                    |r| r.get::<_, String>(0),
                                )
                                .optional()?
                                .map(|s| s.trim().to_ascii_uppercase())
                                .filter(|s| !s.is_empty());
                        }
                    }

                    let bucket = fmt_opt.unwrap_or_else(|| "unknown".to_string());
                    *counts.entry(bucket).or_insert(0) += 1;
                }

                if track_count == 0 {
                    return Ok(RecordedStatsSummary::default());
                }

                let mut ranked: Vec<(String, String, usize)> = counts
                    .into_iter()
                    .map(|(k, c)| {
                        let label = if k == "unknown" {
                            crate::i18n::pick(locale, "未知", "Unknown").to_string()
                        } else {
                            k.clone()
                        };
                        (k, label, c)
                    })
                    .collect();
                ranked.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

                let unknown_item = ranked.iter().find(|i| i.0 == "unknown").cloned();
                let visible = if ranked.len() <= 6 {
                    ranked
                } else {
                    let limit = if unknown_item.is_some() { 4 } else { 5 };
                    let mut out = Vec::new();
                    let mut other_count = 0usize;
                    for item in ranked {
                        if item.0 == "unknown" {
                            continue;
                        }
                        if out.len() < limit {
                            out.push(item);
                        } else {
                            other_count += item.2;
                        }
                    }
                    if let Some(u) = unknown_item {
                        out.push(u);
                    }
                    out.push((
                        "other".to_string(),
                        crate::i18n::pick(locale, "其他", "Other").to_string(),
                        other_count,
                    ));
                    out
                };

                let formats = visible
                    .into_iter()
                    .map(|(key, label, count)| FormatBreakdownItem {
                        key,
                        label,
                        count,
                        percent: (count as f64 / track_count as f64) * 100.0,
                    })
                    .collect();

                Ok(RecordedStatsSummary {
                    seconds,
                    plays,
                    track_count,
                    formats,
                })
            })
            .map_err(Into::into)
    }

    fn query_tracks_projected(
        &self,
        order_clause: &str,
        limit: usize,
    ) -> CoreResult<Vec<ListeningTrackProjection>> {
        let limit = limit.clamp(1, 5_000) as i64;
        let sql = format!(
            "SELECT stat_key, title, artist, cover, cover_source, seconds, plays, skips, completions,
                    first_played_at, last_played_at, source_ids_json, track_snapshot_json
             FROM listening_track_stats
             WHERE seconds > 0.0 OR plays > 0
             ORDER BY {order_clause}
             LIMIT ?1"
        );
        self.db
            .read(|conn| {
                let mut stmt = conn.prepare(&sql)?;
                let mut out = Vec::new();
                for row in stmt.query_map(params![limit], |r| {
                    Ok((
                        ListeningTrackStatRecord {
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
                        },
                        r.get::<_, String>(11)?,
                        r.get::<_, Option<String>>(12)?,
                    ))
                })? {
                    let (record, source_ids_json, snap_json) = row?;
                    let snap_val = snap_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
                    let candidate_id =
                        extract_candidate_track_id(snap_json.as_deref(), &source_ids_json);

                    let source = snap_val
                        .as_ref()
                        .and_then(|v| v.get("source").and_then(|s| s.as_str()))
                        .map(str::to_string)
                        .or_else(|| {
                            serde_json::from_str::<Vec<serde_json::Value>>(&source_ids_json)
                                .ok()
                                .and_then(|arr| {
                                    arr.first()
                                        .and_then(|x| x.get("source").and_then(|s| s.as_str()))
                                        .map(str::to_string)
                                })
                        })
                        .unwrap_or_else(|| "local".to_string());
                    // Resolve local track row when present
                    let local_row: Option<(String, String, f64)> = if source != "local" {None} else if let Some(ref tid) = candidate_id
                    {
                        conn.query_row(
                            "SELECT id, codec, duration FROM tracks WHERE id = ?1 AND source IN ('local','') LIMIT 1",
                            params![tid],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?
                    } else {
                        conn.query_row(
                            "SELECT id, codec, duration FROM tracks WHERE logical_track_key = ?1 LIMIT 1",
                            params![&record.stat_key],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?
                    };

                    let resolved_track_id = local_row
                        .as_ref()
                        .map(|(id, _, _)| id.clone())
                        .or_else(|| (source != "local" && snap_val.as_ref().is_some_and(|v|v.is_object())).then_some(candidate_id).flatten());
                    let duration_sec = local_row
                        .as_ref()
                        .map(|(_, _, d)| *d)
                        .filter(|d| *d > 0.0)
                        .or_else(|| {
                            snap_val
                                .as_ref()
                                .and_then(|v| v.get("duration").and_then(|d| d.as_f64()))
                        })
                        .unwrap_or(0.0);
                    let format = local_row
                        .as_ref()
                        .map(|(_, c, _)| c.trim().to_ascii_uppercase())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            snap_val.as_ref().and_then(|v| {
                                v.get("format")
                                    .or_else(|| v.get("codec"))
                                    .and_then(|s| s.as_str())
                                    .map(|s| s.trim().to_ascii_uppercase())
                            })
                        })
                        .unwrap_or_default();

                    out.push(ListeningTrackProjection {
                        record,
                        resolved_track_id,
                        source,
                        duration_sec,
                        format,
                        snapshot_json: snap_json,
                    });
                }
                Ok(out)
            })
            .map_err(Into::into)
    }

    /// Returns ranked tracks projected with resolved local track IDs, format, and duration.
    pub fn ranked_tracks_projected(
        &self,
        sort_by_plays: bool,
        limit: usize,
    ) -> CoreResult<Vec<ListeningTrackProjection>> {
        let order = if sort_by_plays {
            "plays DESC, seconds DESC, last_played_at DESC"
        } else {
            "seconds DESC, plays DESC, last_played_at DESC"
        };
        self.query_tracks_projected(order, limit)
    }

    /// Returns recent played tracks projected across all sources (`RecentScope::All`).
    pub fn recent_tracks_projected(&self, limit: usize) -> CoreResult<Vec<ListeningTrackProjection>> {
        self.query_tracks_projected("last_played_at DESC, updated_at DESC", limit)
    }

    /// Returns top artists ordered by `plays DESC, seconds DESC, last_played_at DESC` (Electron parity)
    /// and resolves `local_artist_key` when present in the local `artists` table.
    pub fn top_artists_projected(
        &self,
        limit: usize,
    ) -> CoreResult<Vec<ListeningArtistProjection>> {
        let tracks = self.query_tracks("rowid", 10_000)?;
        let mut by_key: HashMap<String, ListeningArtistStatRecord> = HashMap::new();
        for t in tracks {
            let sec = if t.seconds.is_finite() && t.seconds > 0.0 {
                t.seconds
            } else {
                0.0
            };
            let plays = t.plays.max(0);
            if sec <= 0.0 && plays == 0 {
                continue;
            }
            let trimmed = t.artist.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = normalize_logical_track_text(Some(trimmed));
            let key = if key.is_empty() {
                trimmed.to_ascii_lowercase()
            } else {
                key
            };
            let entry = by_key
                .entry(key.clone())
                .or_insert_with(|| ListeningArtistStatRecord {
                    id: key,
                    name: trimmed.to_string(),
                    seconds: 0.0,
                    plays: 0,
                    skips: 0,
                    completions: 0,
                    track_count: 0,
                    last_played_at: 0,
                    cover: None,
                    cover_source: None,
                });
            entry.seconds += sec;
            entry.plays += plays;
            entry.skips += t.skips.max(0);
            entry.completions += t.completions.max(0);
            entry.track_count += 1;
            if t.last_played_at >= entry.last_played_at {
                entry.name = trimmed.to_string();
                entry.last_played_at = t.last_played_at;
                if t.cover.is_some() {
                    entry.cover = t.cover.clone();
                    entry.cover_source = t.cover_source.clone();
                }
            }
        }
        let mut list: Vec<ListeningArtistStatRecord> = by_key.into_values().collect();
        list.sort_by(|a, b| {
            b.plays
                .cmp(&a.plays)
                .then_with(|| {
                    b.seconds
                        .partial_cmp(&a.seconds)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| b.last_played_at.cmp(&a.last_played_at))
        });
        list.truncate(limit);

        self.db
            .read(|conn| {
                let mut out = Vec::with_capacity(list.len());
                for record in list {
                    let local_artist_key: Option<String> = conn
                        .query_row(
                            "SELECT artist_key FROM artists WHERE lower(name) = lower(?1) LIMIT 1",
                            params![&record.name],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let provider_id=conn.query_row("SELECT json_extract(j.value,'$.source') FROM listening_track_stats t, json_each(t.source_ids_json) j WHERE t.artist=?1 AND json_extract(j.value,'$.source') NOT IN ('','local') ORDER BY t.rowid, j.key LIMIT 1",[&record.name],|r|r.get(0)).optional()?;
                    out.push(ListeningArtistProjection {
                        provider_id,
                        record,
                        local_artist_key,
                    });
                }
                Ok(out)
            })
            .map_err(Into::into)
    }
}

fn extract_candidate_track_id(snapshot_json: Option<&str>, source_ids_json: &str) -> Option<String> {
    if let Some(raw) = snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw)
        && let Some(id) = val.get("id").and_then(|s| s.as_str())
        && !id.trim().is_empty()
    {
        return Some(id.trim().to_string());
    }
    if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(source_ids_json) {
        for item in arr {
            if let Some(id) = item
                .get("trackId")
                .or_else(|| item.get("track_id"))
                .and_then(|s| s.as_str())
                && !id.trim().is_empty()
            {
                return Some(id.trim().to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_db::library::{TrackInput, upsert_tracks};

    #[test]
    fn recorded_summary_buckets_over_six_formats_and_projects_rankings() {
        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "t-flac".into(),
                title: "Song Flac".into(),
                artist: "Artist One".into(),
                album: "Alb".into(),
                codec: "flac".into(),
                duration: 210.0,
                source: "local".into(),
                file_path: "D:/music/f.flac".into(),
                ..Default::default()
            }],
        )
        .unwrap();
        let svc = ListeningStatsService::new(db);
        let formats = ["FLAC", "MP3", "AAC", "ALAC", "WAV", "OGG", "OPUS"];
        for (idx, fmt) in formats.iter().enumerate() {
            let count = 8 - idx;
            let key = format!("k-{fmt}");
            let tid = if *fmt == "FLAC" { "t-flac".to_string() } else { format!("t-{fmt}") };
            let snap = serde_json::json!({
                "id": tid,
                "format": fmt,
                "duration": 180.0,
                "source": "local"
            })
            .to_string();
            svc.record_playback_event(
                &ListeningEventInput {
                    stat_key: key,
                    title: format!("Track {fmt}"),
                    artist: if idx % 2 == 0 { "Artist One".into() } else { "Artist Two".into() },
                    day_key: Some("2026-11-20".into()),
                    delta_seconds: (count as f64) * 10.0,
                    delta_plays: (idx as i64) + 1,
                    delta_skips: 0,
                    delta_completions: 0,
                    played_at_ms: Some(1_700_000_000_000 + idx as i64),
                    cover: None,
                    cover_source: None,
                },
                "local",
                &tid,
                Some(&snap),
            )
            .unwrap();
        }
        // Plus one unknown-format track
        svc.record_playback_event(
            &ListeningEventInput {
                stat_key: "k-unknown".into(),
                title: "Track Unknown".into(),
                artist: "Artist One".into(),
                day_key: Some("2026-11-20".into()),
                delta_seconds: 5.0,
                delta_plays: 1,
                delta_skips: 0,
                delta_completions: 0,
                played_at_ms: Some(1_700_000_000_999),
                cover: None,
                cover_source: None,
            },
            "stream",
            "s-unk",
            None,
        )
        .unwrap();

        let summary = svc.recorded_summary().unwrap();
        assert_eq!(summary.track_count, 8);
        assert_eq!(summary.formats.len(), 6);
        assert!(summary.formats.iter().any(|f| f.key == "unknown" && f.label == "未知"));
        assert!(summary.formats.iter().any(|f| f.key == "other" && f.label == "其他"));

        let by_plays = svc.ranked_tracks_projected(true, 10).unwrap();
        assert_eq!(by_plays[0].record.stat_key, "k-OPUS");
        let by_sec = svc.ranked_tracks_projected(false, 10).unwrap();
        assert_eq!(by_sec[0].record.stat_key, "k-FLAC");
        assert_eq!(by_sec[0].resolved_track_id.as_deref(), Some("t-flac"));

        let artists = svc.top_artists_projected(10).unwrap();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].record.name, "Artist One");
        assert!(artists[0].record.plays >= artists[1].record.plays);
        assert!(artists[0].local_artist_key.is_some());
    }

    #[test]
    fn clear_range_preserves_undated_stats_rejects_reversed_range_and_clears_all() {
        let db = TwilightDb::open_in_memory().unwrap();
        let svc = ListeningStatsService::new(db.clone());

        // 1. Seed undated track (only in listening_track_stats, 0 daily rows)
        // 2. Seed partially-dated track (400s/4 plays in track_stats, 100s/1 play on 2026-11-10, 50s/1 play on 2026-11-22)
        // 3. Seed purely-dated track on 2026-11-22 (30s/1 play)
        db.write(|tx| {
            tx.execute(
                "INSERT INTO listening_track_stats
                 (stat_key, title, artist, seconds, plays, skips, completions, first_played_at, last_played_at, source_ids_json, updated_at)
                 VALUES
                 ('undated:1', 'Undated Song', 'A1', 500.0, 5, 1, 2, 1000, 1000, '[]', 1000),
                 ('partial:1', 'Partial Song', 'A2', 450.0, 5, 0, 1, 1000, 2000, '[]', 2000),
                 ('today:1', 'Today Song', 'A3', 30.0, 1, 0, 0, 2000, 2000, '[]', 2000)",
                [],
            )?;
            tx.execute(
                "INSERT INTO listening_daily_stats
                 (day_key, stat_key, seconds, plays, skips, completions, updated_at)
                 VALUES
                 ('2026-11-10', 'partial:1', 100.0, 1, 0, 0, 1000),
                 ('2026-11-22', 'partial:1', 50.0, 1, 0, 1, 2000),
                 ('2026-11-22', 'today:1', 30.0, 1, 0, 0, 2000)",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        // Reversed range must fail without modifying any rows
        let rev = svc.clear_range(Some("2026-11-22"), Some("2026-11-20"));
        assert!(rev.is_err());
        assert_eq!(svc.top_tracks(10).unwrap().len(), 3);

        // Bounded clear of 2026-11-22 deletes only 2 daily rows and subtracts only their deltas
        let deleted = svc
            .clear_range(Some("2026-11-22"), Some("2026-11-22"))
            .unwrap();
        assert_eq!(deleted, 2);

        let tracks = svc.top_tracks(10).unwrap();
        let undated = tracks.iter().find(|t| t.stat_key == "undated:1").unwrap();
        assert!((undated.seconds - 500.0).abs() < 1e-6);
        assert_eq!(undated.plays, 5);
        assert_eq!(undated.skips, 1);
        assert_eq!(undated.completions, 2);

        let partial = tracks.iter().find(|t| t.stat_key == "partial:1").unwrap();
        assert!((partial.seconds - 400.0).abs() < 1e-6);
        assert_eq!(partial.plays, 4);
        assert_eq!(partial.completions, 0);

        // Purely-dated track on 2026-11-22 reached zero on all counters and was removed
        assert!(tracks.iter().all(|t| t.stat_key != "today:1"));

        // Clear remaining dated row on 2026-11-10 -> partial:1 still retains its 300s/3 plays undated portion
        let deleted_prev = svc.clear_range(None, Some("2026-11-15")).unwrap();
        assert_eq!(deleted_prev, 1);
        let tracks_after = svc.top_tracks(10).unwrap();
        let partial_after = tracks_after
            .iter()
            .find(|t| t.stat_key == "partial:1")
            .unwrap();
        assert!((partial_after.seconds - 300.0).abs() < 1e-6);
        assert_eq!(partial_after.plays, 3);
        assert!(tracks_after.iter().any(|t| t.stat_key == "undated:1"));

        // Unbounded clear removes everything from both tables
        svc.clear_range(None, None).unwrap();
        assert!(svc.top_tracks(10).unwrap().is_empty());
        assert_eq!(svc.recorded_summary().unwrap().track_count, 0);
    }

    #[test]
    fn clear_range_eliminates_ieee754_summation_drift_zombie_rows() {
        let db = TwilightDb::open_in_memory().unwrap();
        let svc = ListeningStatsService::new(db.clone());

        // Simulate 3,000 fractional record_event writes across 30 days to induce IEEE-754
        // summation-order drift (~4.74e-9) between listening_track_stats and SUM(listening_daily_stats).
        for idx in 0..3_000usize {
            let day = (idx % 30) + 1;
            let day_key = format!("2026-10-{day:02}");
            let delta_seconds = if idx % 2 == 0 { 0.1 } else { 100.3 };
            svc.record_event(&ListeningEventInput {
                stat_key: "drift:real".into(),
                title: "Drift Track".into(),
                artist: "Drift Artist".into(),
                day_key: Some(day_key),
                delta_seconds,
                delta_plays: i64::from(idx == 0),
                delta_skips: 0,
                delta_completions: 0,
                played_at_ms: Some(1_790_000_000_000 + idx as i64),
                cover: None,
                cover_source: None,
            })
            .unwrap();
        }

        let deleted = svc
            .clear_range(Some("2026-10-01"), Some("2026-10-31"))
            .unwrap();
        assert_eq!(deleted, 30);
        assert_eq!(svc.recorded_summary().unwrap().track_count, 0);
        assert!(svc.top_tracks(10).unwrap().is_empty());

        let (track_rows, daily_rows): (i64, i64) = db
            .read(|conn| {
                let t: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM listening_track_stats",
                    [],
                    |r| r.get(0),
                )?;
                let d: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM listening_daily_stats",
                    [],
                    |r| r.get(0),
                )?;
                Ok((t, d))
            })
            .unwrap();
        assert_eq!(track_rows, 0);
        assert_eq!(daily_rows, 0);
    }

    #[test]
    fn skip_only_track_excluded_from_top_artists_and_recorded_summary() {
        let db = TwilightDb::open_in_memory().unwrap();
        let svc = ListeningStatsService::new(db);
        svc.record_event(&ListeningEventInput {
            stat_key: "skip:only".into(),
            title: "Skipped Track".into(),
            artist: "Echo Quartet".into(),
            day_key: Some("2026-11-22".into()),
            delta_seconds: 0.0,
            delta_plays: 0,
            delta_skips: 1,
            delta_completions: 0,
            played_at_ms: Some(1_790_000_000_000),
            cover: None,
            cover_source: None,
        })
        .unwrap();

        let summary = svc.recorded_summary().unwrap();
        assert_eq!(summary.track_count, 0);
        assert_eq!(summary.plays, 0);
        assert_eq!(summary.seconds, 0.0);
        assert!(svc.ranked_tracks_projected(false, 10).unwrap().is_empty());
        assert!(svc.top_artists_projected(10).unwrap().is_empty());
    }
}
