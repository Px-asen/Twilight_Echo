use super::*;

fn play_mode_kind(mode: PlaybackOrderMode) -> PlayModeKind {
    match mode {
        PlaybackOrderMode::Sequential => PlayModeKind::Sequential,
        PlaybackOrderMode::ListLoop => PlayModeKind::ListLoop,
        PlaybackOrderMode::Repeat => PlayModeKind::RepeatOne,
        PlaybackOrderMode::Shuffle => PlayModeKind::Shuffle,
        PlaybackOrderMode::Heart => PlayModeKind::Heart,
    }
}

/// The playback state a click was made against. `seen` is missing if a song was still opening
/// then: wait for that song here, off the UI thread, and let the click apply to it.
pub(crate) async fn clicked_playback(
    runtime: &Arc<TwilightRuntime>,
    seen: Option<twilight_core::PlaybackCoordinatorState>,
) -> twilight_core::PlaybackCoordinatorState {
    if let Some(state) = seen {
        return state;
    }
    let app = runtime.app().clone();
    tokio::task::spawn_blocking(move || app.playback().snapshot())
        .await
        .unwrap_or_else(|_| runtime.app().playback().snapshot())
}

impl TwilightDesktopApp {
    /// Shows the committed playback state now, or on the first tick after a song that is
    /// still opening is ready.
    pub(crate) fn refresh_playback(&mut self, runtime: &TwilightRuntime, cx: &mut Context<Self>) {
        match runtime.app().playback().try_shared_snapshot() {
            Some(state) => self.project_playback(runtime, &state, cx),
            None => self.playback_stale = true,
        }
    }

    pub(crate) fn project_playback(
        &mut self,
        runtime: &TwilightRuntime,
        state: &twilight_core::PlaybackCoordinatorState,
        cx: &mut Context<Self>,
    ) {
        let covers = CoverResolver::new(runtime);
        let current = state.window.as_ref().and_then(|w| w.current.as_ref());
        self.projected_has_duration = state.clock.duration.is_finite() && state.clock.duration > 0.;
        let display = self
            .audio_commands
            .presentation(state, runtime.app().playback().is_managed_cast());
        self.provider_library.update(cx, |v, cx| {
            v.playback(current.map(|e| (e.track_id.as_str(), e.position)), cx)
        });
        self.discovery_pages.update(cx, |v, cx| {
            v.playback(current.map(|e| (e.track_id.as_str(), e.position)), cx)
        });
        self.cloud_library.update(cx, |v, cx| {
            v.playback(current.map(|e| e.track_id.as_str()), cx)
        });
        let track = current.and_then(|entry| entry.track.as_ref());
        let track_id = current.map(|entry| entry.track_id.clone());
        if self.projected_entry.as_ref() != current {
            self.projected_entry = current.cloned();
            self.projected_snapshot = current
                .and_then(|entry| entry.snapshot_json.as_deref())
                .and_then(|json| serde_json::from_str(json).ok())
                .map(Arc::new);
        }
        // Rebind even on duplicate occurrences of one track. Do not query SQLite
        // for a bookmark list on every playback clock tick.
        if cx
            .try_global::<twilight_shell::player_bar::HifiToolsBridge>()
            .is_none_or(|b| {
                b.bookmarks.occurrence_id.as_deref() != current.map(|e| e.entry_id.as_str())
                    || b.bookmarks.revision != runtime.app().playback().bookmarks_revision()
            })
        {
            self.sync_hifi_tools_bridge(cx);
        }
        let snapshot = self.projected_snapshot.clone();
        let (cover_url, revision) = covers.current_cover(track, snapshot.as_deref());
        self.projected_artwork_revision = revision;
        let cover_changed = self.shell.read(cx).model.playback.cover_url != cover_url;
        if cover_changed && let Some(url) = cover_url.clone() {
            let queue = self.event_queue.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                let result = tokio::task::spawn_blocking(move || {
                    let color = crate::cover_accent::dominant_color(&url);
                    (url, color)
                })
                .await;
                if let Ok((url, color)) = result {
                    push_event(&queue, AppEvent::CoverColorReady(url, color));
                }
            })
            .detach();
        }
        let track_changed = self.shell.read(cx).model.playback.track_id != track_id;
        let new_origin = (state.window.as_ref().map(|w| w.queue.id.as_str()).unwrap_or_default()
            != self.shell.read(cx).model.queue.queue_id)
            .then(|| state.window.as_ref()
                .filter(|w| w.queue.source_kind == "streaming")
                .and_then(|w| runtime.queue_playlist_origin(&w.queue.id).ok().flatten()));
        let occurrence_changed = track_changed
            || current.map(|e| &e.entry_id)
                != self.shell.read(cx).model.queue.selected_entry_id.as_ref();
        // A confirmed play start can change only a recently-played album's order.
        // Read the small revision on transport transitions, not on every presentation tick.
        if state.clock.state == PlaybackTransportState::Playing
            && (occurrence_changed
                || self.playback_stale
                || !self.shell.read(cx).model.playback.is_playing)
            && self.search_library_target.as_ref().is_some_and(|t| {
                t.kind == twilight_core::twilight_db::collection_search::Kind::Albums
            })
            && self.local_pages.read(cx).model.album_view.sort_key
                == twilight_core::twilight_db::album_view::AlbumSort::LastPlayed
        {
            let expected = self
                .library_view
                .as_ref()
                .and_then(|v| v.lock().ok()?.history_revision());
            if let Some(expected) = expected
                && twilight_core::twilight_db::library::get_browse_revision(
                    runtime.app().db(),
                    "albumHistory",
                )
                .is_ok_and(|revision| revision != expected)
            {
                self.refresh_search_library_detail(cx);
            }
        }

        if occurrence_changed {
            // Use the same provider/file/subtrack identity as search rows, not a possibly shared track id.
            let key = snapshot
                .as_ref()
                .and_then(|v| twilight_core::SongSearchPage::row_key(v).ok())
                .or_else(|| {
                    let record = track?;
                    runtime
                        .app()
                        .db()
                        .read(|conn| {
                            twilight_core::twilight_db::music_search::track_data(conn, record)
                                .and_then(|v| twilight_core::SongSearchPage::row_key(&v))
                        })
                        .ok()
                });
            if let Ok(mut shared) = self.shared.lock() {
                shared.streaming.current_playing_track_id = key;
            }
        }
        let text = |key: &str| {
            snapshot
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string()
        };
        let radio_id = snapshot.as_ref().and_then(|s| s["radioStationId"].as_str());
        if let Ok(mut shared) = self.shared.lock() {
            shared.radio_podcast.active_station_id = radio_id.map(str::to_owned);
        }
        let is_live = current.is_some_and(|entry| {
            compact_bar_controller::live_stream(
                &entry.track_id,
                track.is_some(),
                snapshot.as_deref(),
                state.clock.duration,
            )
        });
        let is_radio = current.is_some_and(|entry| {
            compact_bar_controller::is_radio_stream(&entry.track_id, snapshot.as_deref())
        });
        let waveform_peaks = if is_live {
            Vec::new()
        } else if let Some(entry) = current {
            let occ_key = (Some(entry.entry_id.clone()), entry.track_id.clone());
            let cached_hit = self
                .cached_waveform_peaks
                .as_ref()
                .filter(|(eid, tid, _)| eid == &occ_key.0 && tid == &occ_key.1)
                .map(|(_, _, bars)| bars.clone());
            match cached_hit {
                Some(bars) if !bars.is_empty() => bars,
                Some(_) => {
                    if let Some(raw) = runtime
                        .app()
                        .playback()
                        .loudnorm_waveform_peaks(&entry.entry_id)
                    {
                        let bars = twilight_core::tae::decode_waveform_peaks_bars(&raw, 120);
                        self.cached_waveform_peaks = Some((occ_key.0, occ_key.1, bars.clone()));
                        bars
                    } else {
                        Vec::new()
                    }
                }
                None => {
                    let raw = snapshot
                        .as_ref()
                        .and_then(|v| {
                            v.get("waveformPeaks")
                                .or_else(|| {
                                    v.get("replayGain").and_then(|r| r.get("waveformPeaks"))
                                })
                                .and_then(|p| p.as_str())
                        })
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            twilight_core::twilight_db::library::get_track_replaygain_json(
                                runtime.app().db(),
                                &entry.track_id,
                            )
                            .ok()
                            .flatten()
                            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
                            .and_then(|v| {
                                v.get("waveformPeaks")
                                    .and_then(|p| p.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            })
                        })
                        .or_else(|| {
                            runtime
                                .app()
                                .playback()
                                .loudnorm_waveform_peaks(&entry.entry_id)
                        });
                    let bars = raw
                        .as_deref()
                        .map(|s| twilight_core::tae::decode_waveform_peaks_bars(s, 120))
                        .unwrap_or_default();
                    self.cached_waveform_peaks = Some((occ_key.0, occ_key.1, bars.clone()));
                    bars
                }
            }
        } else {
            self.cached_waveform_peaks = None;
            Vec::new()
        };
        let stream_title = if is_live {
            state
                .stream_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let format_badge = track
            .map(|t| t.codec.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| snapshot.as_ref()?.get("format")?.as_str())
            .unwrap_or_default()
            .to_ascii_uppercase();
        let sample_rate_hz = track
            .and_then(|t| t.sample_rate)
            .or_else(|| snapshot.as_ref()?.get("sampleRate")?.as_i64());
        let bit_depth = track
            .and_then(|t| t.bits_per_sample)
            .or_else(|| snapshot.as_ref()?.get("bitDepth")?.as_i64());
        self.shell.update(cx, |shell, cx| {
            if track_changed && current.is_none() {
                shell.model.queue.open = false;
                shell.model.volume_drawer_open = false;
            }
            if occurrence_changed {
                // Decoder telemetry lags a switch. Seed the badges from the new entry until it arrives.
                let hifi = &mut shell.model.hifi;
                hifi.codec.clone_from(&format_badge);
                hifi.sample_rate_hz = sample_rate_hz
                    .and_then(|n| n.try_into().ok())
                    .unwrap_or_default();
                hifi.bit_depth = bit_depth
                    .and_then(|n| n.try_into().ok())
                    .unwrap_or_default();
            }
            let playback = &mut shell.model.playback;
            playback.is_live = is_live;
            playback.is_radio = is_radio;
            playback.stream_title = stream_title;
            playback.waveform_peaks = waveform_peaks;
            playback.track_id = current.map(|entry| entry.track_id.clone());
            playback.title = track
                .map(|track| track.title.clone())
                .unwrap_or_else(|| text("title"));
            playback.artist = track
                .map(|track| track.artist.clone())
                .unwrap_or_else(|| text("artist"));
            playback.artist_credits =
                compact_bar_controller::artist_credits(snapshot.as_deref(), &playback.artist);
            playback.album = track
                .map(|track| track.album.clone())
                .unwrap_or_else(|| text("album"));
            playback.cover_url = cover_url;
            if cover_changed {
                shell.model.hifi.cover_color = None;
            }
            shell.model.hifi.sleep_timer = state.sleep_timer.clone();
            let (sleep, use_cover_theme) = runtime.app().settings().hifi_preferences();
            shell.model.hifi.sleep_default_minutes = sleep.default_minutes;
            shell.model.hifi.use_cover_theme = use_cover_theme;
            shell.model.hifi.tools_enabled = true;
            playback.position_sec = display.position;
            playback.duration_sec = if state.clock.duration.is_finite() && state.clock.duration > 0.
            {
                state.clock.duration
            } else {
                current
                    .map(twilight_core::playback::entry_duration_seconds)
                    .unwrap_or(0.)
            };
            playback.is_playing = display.is_playing;
            playback.is_buffering = display.is_buffering;
            let favorite = runtime.observe_favorite(current);
            playback.is_favorite = favorite.liked;
            playback.favorite_supported = favorite.available;
            playback.volume = display.volume as f32;
            playback.muted = display.volume <= 0.0001;
            playback.play_mode = play_mode_kind(state.play_mode);
            if let Some(window) = &state.window {
                if shell.model.queue.queue_id != window.queue.id
                    || shell.model.queue.revision != window.queue.revision.max(0) as u64
                    || shell.queue_rows.is_none()
                {
                    shell.queue_rows = Some(queue_source(
                        runtime,
                        window.queue.id.clone(),
                        window.queue.revision,
                    ));
                }
                shell.model.queue.queue_id = window.queue.id.clone();
                shell.model.queue.total = window.queue.total;
                shell.model.queue.current_index = usize::try_from(window.queue.index).ok();
                shell.model.queue.revision = window.queue.revision.max(0) as u64;
                shell.model.queue.selected_entry_id = window.queue.selected_entry_id.clone();
                shell.model.queue.can_undo = window.queue.can_undo;
                shell.model.queue.undo_label = window.queue.undo_label.clone();
            } else {
                shell.model.queue.total = 0;
                shell.model.queue.rows.clear();
                shell.model.queue.queue_id.clear();
                shell.model.queue.current_index = None;
                shell.model.queue.selected_entry_id = None;
                shell.model.queue.can_undo = false;
                shell.model.queue.undo_label = None;
                shell.queue_rows = None;
            }
            cx.notify();
        });
        self.sync_queue_workspace(cx);
        self.refresh_palette(cx);
        let playback = self.shell.read(cx).model.playback.clone();
        // Use the bar's resolved metadata, including snapshot-only queue entries and late artwork.
        let active_track =
            track_id
                .as_ref()
                .map(|id| twilight_pages::local_pages::LibraryTrackItem {
                    local_artist_links: track
                        .map(|t| t.local_artist_links.clone())
                        .unwrap_or_default(),
                    id: id.clone(),
                    title: playback.title.clone(),
                    artist: playback.artist.clone(),
                    album: playback.album.clone(),
                    cover_url: playback.cover_url.clone(),
                    duration_sec: playback.duration_sec,
                    format_badge,
                    sample_rate_hz,
                    bit_depth,
                    ..Default::default()
                });
        let local = &self.local_pages.read(cx).model;
        let id_changed = local.active_track_id != track_id;
        if id_changed || local.active_track != active_track {
            self.local_pages.update(cx, |page, cx| {
                if id_changed {
                    page.catalog_anchor = track_id.as_deref().and_then(|id| {
                        self.library_view
                            .as_ref()?
                            .lock()
                            .ok()?
                            .index_of_local_track(id)
                            .ok()
                            .flatten()
                    });
                    page.model.active_track_id = track_id;
                }
                page.model.active_track = active_track;
                cx.notify();
            });
        }
        self.sync_home_playback(cx);
        let occurrence = current.map(|e| e.entry_id.as_str());
        let technical =
            if track_changed || self.playing_music.read(cx).instrument_occurrence() != occurrence {
                let raw = track
                    .and_then(|t| {
                        runtime
                            .app()
                            .db()
                            .read(|c| twilight_core::twilight_db::music_search::track_data(c, t))
                            .ok()
                    })
                    .or_else(|| snapshot.as_deref().cloned())
                    .unwrap_or_default();
                let t = twilight_pages::playing_music::VisualizerTechnical {
                    format: track
                        .map(|t| t.codec.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| raw["format"].as_str().unwrap_or("").into()),
                    rate: track
                        .and_then(|t| t.sample_rate)
                        .or_else(|| raw["sampleRate"].as_i64())
                        .unwrap_or(0)
                        .max(0) as u32,
                    depth: track
                        .and_then(|t| t.bits_per_sample)
                        .or_else(|| raw["bitDepth"].as_i64())
                        .unwrap_or(0)
                        .max(0) as u32,
                    channels: 0,
                    bitrate: track
                        .and_then(|t| t.bitrate)
                        .or_else(|| raw["bitrate"].as_i64())
                        .unwrap_or(0)
                        .max(0) as u64,
                    bytes: raw["size"]
                        .as_u64()
                        .or_else(|| {
                            track
                                .and_then(|t| {
                                    runtime
                                        .app()
                                        .db()
                                        .read(|c| {
                                            Ok(c.query_row(
                                                "SELECT size FROM physical_files WHERE file_key=?1",
                                                [&t.file_key],
                                                |r| r.get::<_, i64>(0),
                                            )?)
                                        })
                                        .ok()
                                })
                                .map(|x| x.max(0) as u64)
                        })
                        .unwrap_or(0),
                    source: track
                        .map(|t| t.source.clone())
                        .unwrap_or_else(|| raw["source"].as_str().unwrap_or("").into()),
                    metadata_bpm: raw["bpmAnalysis"]["bpm"]
                        .as_f64()
                        .or_else(|| raw["bpm"].as_f64()),
                };
                Some(t)
            } else {
                None
            };
        let hifi = &self.shell.read(cx).model.hifi;
        let lyric_rate = hifi.playback_rate;
        let volume = f64::from(playback.volume);
        let accent = if hifi.use_cover_theme {
            hifi.cover_color.unwrap_or(0x1a73e8)
        } else {
            0x7c4dff
        };
        let immersive = self.shell.read(cx).model.window.immersive;
        self.playing_music.update(cx, |page, cx| {
            if let Some(origin) = new_origin {
                page.stage.playlist_origin = origin;
            }
            if let Some(meta) = technical {
                page.bind_instrument(occurrence, meta);
            }
            if page.model.is_playing && !playback.is_playing {
                page.pause_instrument();
            }
            page.stage.fallback_color = accent;
            page.stage.playback_rate = lyric_rate;
            (page.stage.volume, page.stage.muted) = (volume, volume <= 0.0001);
            let model = &mut page.model;
            model.track_title = playback.title.clone();
            model.track_artist = playback.artist.clone();
            model.track_album = playback.album.clone();
            model.cover_url = playback.cover_url.clone();
            model.quality_badge = track
                .map(|track| track.codec.to_ascii_uppercase())
                .unwrap_or_default();
            model.position_sec = playback.position_sec;
            model.duration_sec = playback.duration_sec;
            model.is_playing = playback.is_playing;
            model.is_favorite = playback.is_favorite;
            model.order_mode = state.play_mode;
            if track_changed {
                model.lines.clear();
            }
            if track_changed {
                page.lyrics_changed();
            }
            if immersive {
                cx.notify();
            }
        });
        if self.playing_lyrics.occurrence.as_deref() != current.map(|e| e.entry_id.as_str())
            || track_changed
        {
            self.sync_live_lyrics(current, cx);
        }
        self.playback_stale = false;
    }

    pub(super) fn project_playback_clock(
        &mut self,
        runtime: &TwilightRuntime,
        state: &twilight_core::PlaybackCoordinatorState,
        poll_metadata: bool,
        tick_window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        let model = &self.shell.read(cx).model;
        let clock = &state.clock;
        let display = self
            .audio_commands
            .presentation(state, runtime.app().playback().is_managed_cast());
        if display.volume > 0. {
            self.muted_restore_volume = Some(display.volume);
        }
        let queue = state.window.as_ref().map(|window| &window.queue);
        let entry = state
            .window
            .as_ref()
            .and_then(|window| window.current.as_ref());
        let has_duration = clock.duration.is_finite() && clock.duration > 0.;
        let metadata_changed = self.playback_stale
            || !model.hifi.tools_enabled
            || model.playback.track_id.as_deref() != entry.map(|entry| entry.track_id.as_str())
            || model.queue.selected_entry_id.as_deref()
                != entry.map(|entry| entry.entry_id.as_str())
            || queue.is_some_and(|queue| {
                queue.id != model.queue.queue_id
                    || queue.revision.max(0) as u64 != model.queue.revision
            })
            || queue.is_none() && !model.queue.queue_id.is_empty()
            || model.playback.play_mode != play_mode_kind(state.play_mode)
            || model.hifi.sleep_timer != state.sleep_timer
            || model.playback.is_live
                && model.playback.stream_title.as_deref()
                    != state
                        .stream_title
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
            || self.projected_entry.as_ref() != entry
            || entry.is_some() && self.projected_has_duration != has_duration;
        // Artwork can finish between two successful try_snapshot calls. Only
        // acknowledge its generation once this occurrence has actually seen it.
        let mut artwork_changed = false;
        if !metadata_changed
            && self
                .projected_artwork_revision
                .is_some_and(|r| r != runtime.artwork().revision())
        {
            let (cover, revision) = CoverResolver::new(runtime).current_cover(
                entry.and_then(|e| e.track.as_ref()),
                self.projected_snapshot.as_deref(),
            );
            self.projected_artwork_revision = revision;
            artwork_changed = cover != model.playback.cover_url;
        }
        if metadata_changed
            || artwork_changed
            || (poll_metadata
                && entry.is_some()
                && !model.playback.is_live
                && self.cached_waveform_peaks.is_none())
        {
            self.project_playback(runtime, state, cx);
            if metadata_changed {
                cx.notify();
            }
            return;
        }
        // The metadata projection already parsed the duration for this entry.
        let duration = if has_duration {
            clock.duration
        } else {
            model.playback.duration_sec
        };
        let immersive = model.window.immersive;
        let position_changed = model.playback.position_sec != display.position;
        let transport_changed = model.playback.duration_sec != duration
            || model.playback.is_playing != display.is_playing;
        let clock_changed = position_changed || transport_changed;
        let controls_changed = transport_changed
            || model.playback.is_buffering != display.is_buffering
            || model.playback.volume != display.volume as f32;
        let rate = model.hifi.playback_rate;
        let rate_changed = self.playing_music.read(cx).stage.playback_rate != rate;
        if position_changed || controls_changed {
            self.shell.update(cx, |shell, cx| {
                let redraw = controls_changed
                    || tick_window.is_none_or(|window| {
                        shell.playback_position_needs_redraw(display.position, window, cx)
                    });
                shell.model.playback.position_sec = display.position;
                shell.model.playback.duration_sec = duration;
                shell.model.playback.is_playing = display.is_playing;
                shell.model.playback.is_buffering = display.is_buffering;
                shell.model.playback.volume = display.volume as f32;
                shell.model.playback.muted = display.volume <= 0.0001;
                if redraw {
                    cx.notify();
                }
            });
        }
        if clock_changed || controls_changed || rate_changed {
            self.playing_music.update(cx, |page, cx| {
                page.stage.playback_rate = rate;
                (page.stage.volume, page.stage.muted) = (display.volume, display.volume <= 0.0001);
                if page.model.is_playing && !display.is_playing {
                    page.pause_instrument();
                }
                page.model.position_sec = display.position;
                page.model.duration_sec = duration;
                page.model.is_playing = display.is_playing;
                if immersive {
                    cx.notify();
                }
            });
        }
        if transport_changed {
            self.sync_home_playback(cx);
        }
        if controls_changed {
            self.refresh_palette(cx);
        }
        if poll_metadata {
            self.poll_playback_extras(runtime, entry, cx);
        }
    }

    fn poll_playback_extras(
        &mut self,
        runtime: &TwilightRuntime,
        entry: Option<&twilight_core::twilight_db::queue::QueueEntryView>,
        cx: &mut Context<Self>,
    ) {
        let favorite = runtime.observe_favorite(entry);
        let (sleep, use_cover_theme) = runtime.app().settings().hifi_preferences();
        let m = &self.shell.read(cx).model;
        let favorite_changed = m.playback.is_favorite != favorite.liked
            || m.playback.favorite_supported != favorite.available;
        let theme_changed = m.hifi.use_cover_theme != use_cover_theme;
        let peaks = entry
            .filter(|_| !m.playback.is_live && m.playback.waveform_peaks.is_empty())
            .and_then(|e| {
                runtime
                    .app()
                    .playback()
                    .loudnorm_waveform_peaks(&e.entry_id)
            })
            .map(|raw| twilight_core::tae::decode_waveform_peaks_bars(&raw, 120))
            .filter(|peaks| !peaks.is_empty());
        if !favorite_changed
            && !theme_changed
            && peaks.is_none()
            && m.hifi.sleep_default_minutes == sleep.default_minutes
        {
            return;
        }
        let immersive = m.window.immersive;
        let accent = if use_cover_theme {
            m.hifi.cover_color.unwrap_or(0x1a73e8)
        } else {
            0x7c4dff
        };
        if let (Some(entry), Some(peaks)) = (entry, peaks.as_ref()) {
            self.cached_waveform_peaks = Some((
                Some(entry.entry_id.clone()),
                entry.track_id.clone(),
                peaks.clone(),
            ));
        }
        self.shell.update(cx, |shell, cx| {
            let m = &mut shell.model;
            m.playback.is_favorite = favorite.liked;
            m.playback.favorite_supported = favorite.available;
            m.hifi.sleep_default_minutes = sleep.default_minutes;
            m.hifi.use_cover_theme = use_cover_theme;
            if let Some(peaks) = peaks {
                m.playback.waveform_peaks = peaks;
            }
            cx.notify();
        });
        if favorite_changed || theme_changed {
            self.playing_music.update(cx, |page, cx| {
                page.model.is_favorite = favorite.liked;
                page.stage.fallback_color = accent;
                if immersive {
                    cx.notify();
                }
            });
        }
    }
}

pub(crate) fn source_quality_tier(
    track: bool,
    codec: &str,
    format: &str,
    rate: u32,
    bits: u32,
    bps: u64,
) -> &'static str {
    if !track {
        "IDLE"
    } else if [codec, format]
        .iter()
        .flat_map(|s| s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_'))
        .any(|w| {
            ["DSF", "DFF", "DSD", "SACD"]
                .iter()
                .any(|name| w.eq_ignore_ascii_case(name))
        })
    {
        "DSD"
    } else if rate >= 88200 || bits >= 24 {
        "HI-RES"
    } else if codec == "ALAC" || (rate >= 44100 && bits >= 16 && bps == 0) {
        "LOSSLESS"
    } else if bps >= 320000 {
        "HIGH"
    } else if bps > 0 {
        "LOSSY"
    } else {
        "STANDARD"
    }
}
