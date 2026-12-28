use super::*;

/// Keep at most the two hydrated items needed for the acknowledged window.
/// Provider bindings, measured loudness, and queue-end markers are applied separately.
#[derive(Default)]
pub(super) struct NativeBaseItems {
    version: Option<ReadVersion>,
    slots: [Option<(QueueEntryView, TaeQueueItem)>; 2],
}

impl NativeBaseItems {
    fn refresh(&mut self, db: &TwilightDb) {
        let version = db.read_version().ok();
        if version != self.version {
            self.slots = [None, None];
            self.version = version;
        }
    }

    fn item(&mut self, slot: usize, db: &TwilightDb, entry: &QueueEntryView) -> TaeQueueItem {
        if let Some((cached_entry, item)) = &self.slots[slot]
            && cached_entry == entry
        {
            return item.clone();
        }
        let (ext, hydrated) = load_queue_ext(db, entry);
        let item = build_tae_queue_item_from_ext(entry, ext);
        self.slots[slot] = (hydrated && self.version.is_some())
            .then(|| (entry.clone(), item.clone()));
        item
    }
}

impl PlaybackCoordinator {
    pub(super) fn sync_native_window(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
    ) -> CoreResult<()> {
        // A cast device answers separately and reports its own loading state.
        let _opening = (!self.is_managed_cast())
            .then(|| self.publish_opening(win, mode, auto_play, start_position_sec));
        self.sync_native_window_inner(win, mode, auto_play, start_position_sec, true)
    }
    pub(super) fn sync_native_window_inner(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
        count_start: bool,
    ) -> CoreResult<()> {
        if self.is_managed_cast(){
            if let Some(cur)=&win.current { *self.cast_route.pending.lock()=Some((cur.entry_id.clone(),auto_play,start_position_sec)); self.cast_route.wake.notify_one(); }
            return Ok(());
        }
        let Some(stack) = self.native.get() else {
            if count_start {
                *self.last_played_entry.lock() = None;
            }
            if count_start && auto_play && let Some(current) = &win.current {
                self.record_played_entry(current, mode, now_epoch_ms());
            }
            return Ok(());
        };
        // The queue clock is restored before the runtime discovers providers. Keep the
        // paused position without handing an unresolved capability to the decoder.
        if !auto_play && !self.provider_slots.attached.load(std::sync::atomic::Ordering::Acquire)
          && (matches!(win.queue.source_kind.as_str(),"legacy"|"electron-active") || win.current.as_ref().and_then(crate::hub::provider_audio::source).is_some()){
            self.automix.invalidate(Some(stack), "new_preparation");
            self.provider_slots.bind(win);*self.native_window.lock()=None;return Ok(());
        }
        self.automix.invalidate(Some(stack), "new_preparation");
        *self.native_window.lock() = None;
        *self.stream_title.lock() = None;
        let mut base_items = NativeBaseItems::default();
        let items = self.native_items(win, mode, &mut base_items);
        if items.is_empty() {
            return Ok(());
        }
        let gen_start = stack.engine.generation();
        let native_mode = to_native_play_mode_str(mode);
        let rebound = stack
            .engine
            .rebind_queue(&items, 0, native_mode, items.first(), 0)?;
        if !rebound {
            stack.engine.load_queue(&items, 0)?;
            stack.engine.set_play_mode(native_mode)?;
        }
        let source = &items[0].source;
        self.provider_slots.with_open_error(source, || {
            if auto_play {
                stack.engine.play(source, start_position_sec)
            } else {
                stack.engine.load(source, start_position_sec)
            }
        })?;
        let info = stack.engine.playback_info()?;
        if stack.engine.generation() != gen_start {
            *self.native_window.lock() = None;
            return Err(tae::TaeError::EngineOperation(
                "audio host restarted during window sync".into(),
            )
            .into());
        }
        self.last_engine_generation
            .store(gen_start, Ordering::Release);
        self.engine_events
            .lock()
            .drain_stale_crash_events(gen_start);
        let pref_rev = self.preferences_revision();
        *self.native_window.lock() = Some(NativeWindowCursor {
            items,
            base_items,
            stream_kind: None,
            revision: info.queue_revision,
            mode: native_mode.into(),
            failed: false,
            terminal_boundary: false,
            track_serial: info.natural_boundaries.track_serial,
            queue_serial: info.natural_boundaries.queue_serial,
            preferences_rev: pref_rev,
        });
        if count_start {
            *self.last_played_entry.lock() = None;
        }
        self.reapply_active_ab_loop(stack);
        if count_start && auto_play && let Some(current) = &win.current {
            self.record_played_entry(current, mode, now_epoch_ms());
        }
        Ok(())
    }

    pub(super) fn native_record_item(&self,entry:&QueueEntryView)->TaeQueueItem{
        let mut item = build_tae_queue_item(&self.db, entry);
        self.apply_original_source(entry, &mut item);
        item
    }

    fn apply_original_source(&self, entry: &QueueEntryView, item: &mut TaeQueueItem) {
        if let Some(source) = self.provider_slots.original_source(entry) {
            item.source = source;
            item.sub_track = None;
        }
    }

    pub(super) fn native_items(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        base_items: &mut NativeBaseItems,
    ) -> Vec<TaeQueueItem> {
        let is_auto = win.queue.source_kind == "streaming" && self.is_automatic_queue(&win.queue.id);
        self.native_items_for_queue(win, mode, is_auto, base_items)
    }

    pub(super) fn native_items_for_queue(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        is_auto: bool,
        base_items: &mut NativeBaseItems,
    ) -> Vec<TaeQueueItem> {
        base_items.refresh(&self.db);
        let mut items = Vec::with_capacity(2);
        let mut add_item = |entry: &QueueEntryView, logical_end: bool| {
            let mut item = base_items.item(items.len(), &self.db, entry);
            self.apply_original_source(entry, &mut item);
            self.loudnorm.overlay(&mut item);
            item.logical_queue_end = Some(logical_end);
            items.push(item);
        };
        if !is_auto {
            self.provider_slots.bind(win);
            for entry in win.current.iter().chain(win.next.iter().filter(|next| {
                win.current
                    .as_ref()
                    .is_none_or(|c| c.entry_id != next.entry_id)
            })) {
                add_item(
                    entry,
                    mode != PlaybackOrderMode::Repeat && entry.position + 1 == win.queue.total,
                );
            }
            return items;
        }

        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let next_eligible = if mode == PlaybackOrderMode::Repeat {
            None
        } else if let Some(next) = win
            .next
            .as_ref()
            .filter(|next| win.current.as_ref().is_none_or(|c| c.entry_id != next.entry_id))
            && self.is_entry_automatically_eligible(next).unwrap_or(true)
        {
            Some(next.clone())
        } else {
            self.find_eligible_automatic_entry(&win.queue, 1, wrap, 100)
                .ok()
                .flatten()
                .filter(|next| win.current.as_ref().is_none_or(|c| c.entry_id != next.entry_id))
        };

        // A skipped row must not occupy the provider slot used by native preload.
        self.provider_slots.bind_next(win, next_eligible.as_ref());
        if let Some(current) = &win.current {
            add_item(
                current,
                mode != PlaybackOrderMode::Repeat
                    && (current.position + 1 == win.queue.total || next_eligible.is_none() && !wrap),
            );
        }
        if let Some(next) = &next_eligible {
            add_item(
                next,
                mode != PlaybackOrderMode::Repeat && next.position + 1 == win.queue.total,
            );
        }
        items
    }
}

/// Metadata duration, in seconds, for a queued recording before the decoder reports its length.
pub fn entry_duration_seconds(entry: &QueueEntryView) -> f64 {
    if let Some(ref tr) = entry.track {
        return if tr.duration.is_finite() && tr.duration >= 0.0 {
            tr.duration
        } else {
            0.0
        };
    }
    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        if let Some(s) = val
            .get("duration")
            .or_else(|| val.get("durationSeconds"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return s;
        }
        if let Some(ms) = val
            .get("durationMs")
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return ms / 1_000.0;
        }
    }
    0.0
}

pub(super) fn resolve_entry_source(entry: &QueueEntryView) -> String {
    if let Some(s)=crate::hub::provider_audio::source(entry){return s;}
    if let Some(ref tr) = entry.track
        && !tr.portable_path.is_empty()
    {
        return tr.portable_path.clone();
    }
    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        for key in ["streamUrl", "url", "filePath", "portablePath"] {
            if let Some(s) = val
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return s.to_string();
            }
        }
    }
    if let Some(raw) = entry.snapshot_json.as_deref()
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(raw)
        && let Some(source) = value["source"]
            .as_str()
            .filter(|s| s.contains('/') || s.contains('\\') || s.contains(':'))
    {
        // Legacy native snapshots use `source` for a URI; TrackData uses it for a provider ID.
        return source.to_owned();
    }
    entry.track_id.clone()
}

#[derive(Default)]
struct HydratedQueueExt {
    replay_gain: Option<TaeReplayGainTags>,
    sacd_source: Option<String>,
    sub_track: Option<String>,
}

fn parse_replay_gain_from_value(
    val: &serde_json::Value,
    out: &mut TaeReplayGainTags,
    has_any: &mut bool,
) {
    let pick = |keys: &[&str]| -> Option<f64> {
        for k in keys {
            if let Some(n) = val.get(*k).and_then(|v| v.as_f64())
                && n.is_finite()
            {
                return Some(n);
            }
        }
        None
    };

    if out.track_gain_db.is_none()
        && let Some(v) = pick(&[
            "replayGainTrackGainDb",
            "replayGainTrackDb",
            "trackGainDb",
            "r128TrackGainDb",
        ])
    {
        out.track_gain_db = Some(v);
        *has_any = true;
    }
    if out.album_gain_db.is_none()
        && let Some(v) = pick(&[
            "replayGainAlbumGainDb",
            "replayGainAlbumDb",
            "albumGainDb",
            "r128AlbumGainDb",
        ])
    {
        out.album_gain_db = Some(v);
        *has_any = true;
    }
    if out.track_peak.is_none()
        && let Some(v) = pick(&["replayGainTrackPeak", "trackPeak"])
    {
        out.track_peak = Some(v);
        *has_any = true;
    }
    if out.album_peak.is_none()
        && let Some(v) = pick(&["replayGainAlbumPeak", "albumPeak"])
    {
        out.album_peak = Some(v);
        *has_any = true;
    }
    if out.track_lufs.is_none()
        && let Some(v) = pick(&["trackLufs", "lufsIntegrated"])
    {
        out.track_lufs = Some(v);
        *has_any = true;
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static QUEUE_EXT_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn load_queue_ext(db: &TwilightDb, entry: &QueueEntryView) -> (HydratedQueueExt, bool) {
    let mut ext = HydratedQueueExt::default();
    let mut rg = TaeReplayGainTags::default();
    let mut has_rg = false;

    let track_id = &entry.track_id;
    let file_key = entry.track.as_ref().map(|t| t.file_key.as_str());
    let snapshot_only = entry
        .snapshot_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .is_some_and(|value| value["playlistSourceSnapshot"] == true);

    let rows = db.read(|conn| {
        let te: Option<(Option<String>, Option<String>)> = if snapshot_only {
            None
        } else {
            #[cfg(test)]
            QUEUE_EXT_QUERIES.set(QUEUE_EXT_QUERIES.get() + 1);
            conn.prepare_cached(
                "SELECT replaygain_json, source_payload_json FROM track_ext WHERE track_id = ?1",
            )?.query_row(
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        };

        let pf: Option<(Option<f64>, Option<f64>, Option<f64>)> = if let Some(fk) = file_key {
            #[cfg(test)]
            QUEUE_EXT_QUERIES.set(QUEUE_EXT_QUERIES.get() + 1);
            conn.prepare_cached(
                "SELECT replaygain_track_db, replaygain_album_db, lufs_integrated FROM physical_files WHERE file_key = ?1",
            )?.query_row(
                params![fk],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
        } else {
            None
        };
        let (replay_gain, source) = te.unwrap_or_default();
        Ok((replay_gain, source, pf))
    });
    let hydrated = rows.is_ok();
    if let Ok((rg_json, src_json, pf_rg)) = rows {
        if let Some(raw_rg) = rg_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_rg)
        {
            parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
        }
        if let Some(raw_src) = src_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_src)
        {
            parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
            ext.sub_track = val["subTrack"].as_str().map(str::to_owned);
            if let Some(s) = val["sacdSource"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ext.sacd_source = Some(s.to_string());
            }
        }
        if let Some((t_db, a_db, lufs)) = pf_rg {
            if rg.track_gain_db.is_none()
                && let Some(v) = t_db
            {
                rg.track_gain_db = Some(v);
                has_rg = true;
            }
            if rg.album_gain_db.is_none()
                && let Some(v) = a_db
            {
                rg.album_gain_db = Some(v);
                has_rg = true;
            }
            if rg.track_lufs.is_none()
                && let Some(v) = lufs
            {
                rg.track_lufs = Some(v);
                has_rg = true;
            }
        }
    }

    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
        if ext.sacd_source.is_none()
            && let Some(s) = val["sacdSource"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            ext.sacd_source = Some(s.to_string());
        }
    }

    if has_rg {
        ext.replay_gain = Some(rg);
    }
    (ext, hydrated)
}

/// Converts a SQLite [`QueueEntryView`] (hydrating `track_ext` ReplayGain & SACD sub-track URIs)
/// into a native [`TaeQueueItem`] matching `QueueManager.cpp` expectations.
pub fn build_tae_queue_item(db: &TwilightDb, entry: &QueueEntryView) -> TaeQueueItem {
    build_tae_queue_item_from_ext(entry, load_queue_ext(db, entry).0)
}

fn build_tae_queue_item_from_ext(entry: &QueueEntryView, mut ext: HydratedQueueExt) -> TaeQueueItem {
    let base_source = resolve_entry_source(entry);
    let granted=base_source.starts_with("twilight-provider://audio/");
    if granted{ext.sacd_source=None;ext.sub_track=None;}
    match entry.track.as_ref() {
        Some(tr) => {
            // Existing explicit SACD URIs already contain area/track routing.
            let sub_track = if ext.sacd_source.is_none() && tr.sacd_iso_track.is_none() {
                ext.sub_track
            } else {
                None
            };
            let source = if let Some(sacd_uri) = ext.sacd_source {
                sacd_uri
            } else if let Some(n) = tr.sacd_iso_track
                && !granted && !base_source.contains("?area=")
            {
                format!("{base_source}?area=2ch&track={n}")
            } else {
                base_source
            };
            let cue_start_seconds = tr.cue_start_sec;
            let cue_end_seconds = cue_start_seconds.map(|s| {
                tr.cue_end_sec
                    .unwrap_or_else(|| s + tr.duration.max(0.001))
                    .max(s + 0.001)
            });
            let (rg_track, rg_album, rg_t_peak, rg_a_peak) = ext
                .replay_gain
                .as_ref()
                .map(|rg| {
                    (
                        rg.track_gain_db,
                        rg.album_gain_db,
                        rg.track_peak,
                        rg.album_peak,
                    )
                })
                .unwrap_or((None, None, None, None));

            TaeQueueItem {
                queue_entry_id:Some(entry.entry_id.clone()),
                id: entry.entry_id.clone(),
                logical_queue_end: None,
                source,
                title: Some(tr.title.clone()),
                artist: Some(tr.artist.clone()),
                album: Some(tr.album.clone()),
                duration_ms: Some((tr.duration.max(0.0) * 1_000.0).round() as u64),
                duration_seconds: Some(tr.duration),
                cue_range: None,
                cue_start_seconds,
                cue_end_seconds,
                cue_virtual_pregap_seconds: None,
                sub_track,
                measured_integrated_lufs:None,measured_true_peak_db:None,
                replay_gain: ext.replay_gain,
                replay_gain_track_db: rg_track,
                replay_gain_album_db: rg_album,
                replay_gain_track_peak: rg_t_peak,
                replay_gain_album_peak: rg_a_peak,
            }
        }
        None => {
            let (rg_track, rg_album, rg_t_peak, rg_a_peak) = ext
                .replay_gain
                .as_ref()
                .map(|rg| {
                    (
                        rg.track_gain_db,
                        rg.album_gain_db,
                        rg.track_peak,
                        rg.album_peak,
                    )
                })
                .unwrap_or((None, None, None, None));
            let snap_val = entry
                .snapshot_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
            let snap_str = |key: &str| -> Option<String> {
                snap_val
                    .as_ref()
                    .and_then(|v| v.get(key))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            };
            let dur_sec = entry_duration_seconds(entry);
            let cue_start_seconds = snap_val
                .as_ref()
                .and_then(|v| {
                    v["cueRange"]["startSeconds"]
                        .as_f64()
                        .or_else(|| v["cueStartSec"].as_f64())
                })
                .filter(|v| v.is_finite() && *v >= 0.);
            let cue_end_seconds = snap_val
                .as_ref()
                .and_then(|v| {
                    v["cueRange"]["endSeconds"]
                        .as_f64()
                        .or_else(|| v["cueEndSec"].as_f64())
                })
                .filter(|v| v.is_finite() && cue_start_seconds.is_some_and(|s| *v > s));
            TaeQueueItem {
                queue_entry_id:Some(entry.entry_id.clone()),
                id: entry.entry_id.clone(),
                source: ext.sacd_source.unwrap_or(base_source),
                title: snap_str("title"),
                artist: snap_str("artist"),
                album: snap_str("album"),
                duration_ms: (dur_sec > 0.0).then_some((dur_sec * 1_000.0).round() as u64),
                duration_seconds: (dur_sec > 0.0).then_some(dur_sec),
                cue_start_seconds,
                cue_end_seconds,
                sub_track: snap_str("subTrack"),
                replay_gain: ext.replay_gain,
                replay_gain_track_db: rg_track,
                replay_gain_album_db: rg_album,
                replay_gain_track_peak: rg_t_peak,
                replay_gain_album_peak: rg_a_peak,
                ..Default::default()
            }
        }
    }
}
