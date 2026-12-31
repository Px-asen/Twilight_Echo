use super::*;

impl TwilightDesktopApp {
    fn refresh_artwork(&mut self, rt: &TwilightRuntime, window: &Window, cx: &mut Context<Self>) {
        self.sync_account_badge(cx);
        // The home charts store resolved URIs. Keep those up to date even when
        // unmounted; other views look up their images when they next render.
        let local_mounted = window.was_view_rendered(self.local_pages.entity_id());
        self.local_pages.update(cx, |page, cx| {
            let charts = crate::library_projection::refresh_ncm_toplist_covers(
                rt,
                &mut page.model.ncm_toplists,
            );
            if local_mounted
                && (page.awaiting_artwork() || (charts && page.model.route == LocalPageRoute::Home))
            {
                cx.notify();
            }
        });
        for view in [
            self.provider_library.entity_id(),
            self.provider_accounts.entity_id(),
            self.cloud_library.entity_id(),
        ] {
            if window.was_view_rendered(view) {
                gpui::App::notify(cx, view);
            }
        }
        if window.was_view_rendered(self.discovery_pages.entity_id()) {
            self.discovery_pages
                .update(cx, |v, cx| v.artwork_changed(cx));
        }
        if window.was_view_rendered(self.artist_profile.entity_id()) {
            self.artist_profile
                .update(cx, |v, cx| v.artwork_changed(cx));
        }
        // Search results and queue rows render directly inside the shell.
        let model = &self.shell.read(cx).model;
        if (model.queue.open
            || model.active_page_id == "search"
            || model
                .playback
                .cover_url
                .as_deref()
                .is_some_and(|s| s.starts_with("twilight-media://image/native-")))
            && window.was_view_rendered(self.shell.entity_id())
        {
            gpui::App::notify(cx, self.shell.entity_id());
        }
    }

    pub(super) fn tick_live_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tick_local_domain(cx);
        self.tick_window_domain();
        if !self.audio_presentation_suspended {
            self.tick_dsp_domain(window, cx);
        }
        self.tick_settings_domain(cx);
        self.tick_appearance_domain(cx);
        self.tick_plugins_domain(cx);
        self.tick_native_rhine(window, cx);
        if let Some(v) = &self.sdk_collection {
            v.update(cx, |v, cx| v.poll(cx));
        }
        self.tick_shell_notices(cx);
        wallpaper_movie::webview_experience::tick(self, window, cx);
        self.tick_wallpaper_movie(cx);
        #[cfg(target_os = "macos")]
        self.sync_wallpaper_page(window, cx);
        if !self.is_tour_mode
            && let Some(rt) = self.runtime.as_ref()
            && (self.dynamic_island_win.is_some() || rt.experience_host().overlay_visible())
            && cx.try_global::<SessionContext>().is_some()
        {
            let eq = self.event_queue.clone();
            let cb = DynamicIslandCallbacks {
                on_command: Some(Arc::new(move |cmd| {
                    push_event(&eq, AppEvent::MiniCommand(cmd))
                })),
                ..Default::default()
            };
            if let Err(err) = crate::plugin_island::reconcile_with_lyrics(
                &mut self.dynamic_island_win,
                rt,
                self.main_display,
                cb,
                true,
                Some(&self.seed_bundle.dynamic_island_lyrics),
                cx,
            ) {
                tracing::warn!(%err,"plugin overlay window");
            }
        }
        self.expire_displayed_metadata(cx);
        self.poll_home_signal(cx);
        if !self.is_tour_mode {
            self.poll_zones(cx);
        }
        let now = Instant::now();
        self.last_tick = now;
        let telemetry_due =
            now.duration_since(self.last_telemetry_poll) >= Duration::from_millis(500);
        if telemetry_due {
            self.last_telemetry_poll = now;
            // Only mounted shared panels rely on the polling cadence. The
            // ordinary library and player have their own change notifications.
            let m = &self.shell.read(cx).model;
            if m.active_tool.is_some()
                || m.hifi.open
                || m.hifi.sleep_timer.is_some()
                || matches!(
                    m.active_page_id.as_str(),
                    "radio" | "network" | "plugins" | "zones"
                )
                || self.dialogs_host.read(cx).model.active_dialog.is_some()
            {
                cx.notify();
            }
        }
        if let Ok(mut shared) = self.shared.lock() {
            let ready = crate::desktop_session::ready(cx);
            if shared.settings_workspace.window_lifecycle.ready != ready {
                shared.settings_workspace.window_lifecycle.ready = ready;
                cx.notify();
            }
        }

        if self.is_tour_mode {
            // Keep companion spring animations crisp without mutating tour playback position.
            let now_ms = now_epoch_ms().max(0) as u64;
            if let Some(handle) = &self.mini_player_win {
                let _ = handle.update(cx, |w, _, cx| {
                    if w.step_animations(now, now_ms) {
                        cx.notify();
                    }
                });
            }
            if let Some(handle) = &self.dynamic_island_win {
                let _ = handle.update(cx, |w, _, cx| {
                    if w.tick(now, now_ms) {
                        cx.notify();
                    }
                });
            }
            return;
        }

        // Poll native audio playback & visualization tap when `TwilightRuntime` is live.
        if let Some(rt) = self.runtime.clone() {
            self.sync_runtime_views(&rt, window, cx);
            let playback = rt.app().playback().try_shared_snapshot();
            let mut opening = None;
            if let Some(st) = &playback {
                self.project_playback_clock(&rt, st, telemetry_due, Some(window), cx);
                self.tick_movie_surface(&rt, st, window, cx);
            } else {
                // A switch holds the transport until its audio is open, which can take seconds.
                // The song it selected is already known, so show that one meanwhile.
                opening = rt.app().playback().opening_snapshot();
                if let Some(st) = &opening {
                    self.playback_stale = false;
                    self.project_playback_clock(&rt, st, false, Some(window), cx);
                    self.playback_stale = true;
                }
            }
            // A busy transport can miss one snapshot. Keep the last projected state in that case.
            self.tick_audio_presentation(&rt, playback.as_deref(), now, telemetry_due, window, cx);
            self.project_secondary_windows(playback.as_deref().or(opening.as_ref()), cx);
        } else {
            self.project_secondary_windows(None, cx);
        }
        self.write_audit_state(window, cx);
    }

    fn sync_runtime_views(
        &mut self,
        rt: &TwilightRuntime,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let h = &self.shell.read(cx).model.hifi;
        let show = h.open && h.active_tab == twilight_shell::view_model::HifiPanelTab::Output;
        if self.output_extras_open != show {
            self.output_extras_open = show;
            self.output_extras
                .update(cx, |e, cx| if show { e.enter(cx) } else { e.leave(cx) });
        }
        if !self.output_extras_watching && rt.app().playback().native().is_some() {
            self.output_extras_watching = true;
            self.output_extras.update(cx, |e, cx| e.watch(cx));
        }
        if let Ok(s) = self.shared.lock() {
            let visible = s.active_tool == Some(TitleBarTool::Settings)
                && s.settings_workspace.active_section == SettingsSectionKey::Playback;
            if self.settings_audio_visible != visible {
                self.settings_audio_visible = visible;
                let panels = s.settings_audio_panels.clone();
                drop(s);
                if let Some(panels) = panels {
                    for v in panels {
                        v.update(cx, |p, cx| if visible { p.enter(cx) } else { p.leave(cx) });
                    }
                }
            }
        }
        self.provider_accounts.update(cx, |a, cx| a.probe_title(cx));
        let art = rt.artwork().revision();
        if art != self.last_artwork_revision {
            self.last_artwork_revision = art;
            self.refresh_artwork(rt, window, cx);
        }
        let initial_catalog = self.catalog_updates.is_none();
        let catalog = self
            .catalog_updates
            .get_or_insert_with(|| rt.app().subscribe_catalog_index());
        if initial_catalog || catalog.has_changed().unwrap_or(false) {
            let status = catalog.borrow_and_update().clone();
            if !matches!(
                status,
                twilight_core::catalog_index::CatalogIndexStatus::Indexing
            ) {
                self.refresh_clean_rating(self.rating_generation(), cx);
            }
        }
        let initial = self.scan_updates.is_none();
        let updates = self
            .scan_updates
            .get_or_insert_with(|| rt.app().scan_service().subscribe());
        if initial || updates.has_changed().unwrap_or(false) {
            let snapshot = updates.borrow_and_update().clone();
            if let Ok(mut state) = self.shared.lock() {
                project_scan(&snapshot, &mut state.settings_workspace);
            }
            cx.notify();
            if snapshot.job_id > 0 && !snapshot.state.is_active() {
                self.refresh_library(cx);
            }
        }
        self.project_podcast_progress(rt);
    }

    fn tick_movie_surface(
        &mut self,
        rt: &Arc<TwilightRuntime>,
        st: &twilight_core::PlaybackCoordinatorState,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.playing_music.read(cx);
        let active = self.shell.read(cx).model.window.immersive
            && !page.model.visualizer_open
            && !page.shows_apple_page();
        if active
            || self.movie.has_surface_work()
            || self.shell.read(cx).model.window.mv_cinema_active
        {
            let projection = self.movie.sync(rt, st, active, page.stage.mv_dark_text, cx);
            let cinema = projection.surface.is_some()
                && projection.mode == twilight_gpu_fx::MvDisplayMode::Cinema;
            let pos = window.mouse_position();
            let (x, y) = (f32::from(pos.x), f32::from(pos.y));
            let view = window.viewport_size();
            let h = f32::from(view.height);
            let w = f32::from(view.width);
            let hover = window.is_window_hovered();
            let shell = &self.shell.read(cx).model;
            let pb = twilight_shell::player_bar::resolve_player_bar_geometry(shell).bounds;
            let bar = x >= pb.x && x <= pb.x + pb.width && y >= pb.y && y <= pb.y + pb.height;
            let on_controls = shell.window.mv_cinema_revealed
                && hover
                && (y <= 40. || bar || (y < 103. && (x < 175. || x > w - 100.)));
            let hold = on_controls
                || self.playing_music.read(cx).holds_movie_chrome()
                || shell.volume_drawer_open
                || shell.queue.open
                || shell.hifi.open;
            let shown = self
                .cinema
                .tick(cinema, hover.then_some((x, y)), h, hold, Instant::now());
            let chrome_changed =
                shell.window.mv_cinema_active != cinema || shell.window.mv_cinema_revealed != shown;
            if chrome_changed {
                self.shell.update(cx, |s, cx| {
                    s.model.window.mv_cinema_active = cinema;
                    s.model.window.mv_cinema_revealed = shown;
                    cx.notify();
                });
                cx.notify();
            }
            self.playing_music.update(cx, |page, cx| {
                if !cinema {
                    page.reset_movie_hover();
                }
                // A live video surface can change pixels in place. Without one,
                // don't invalidate a stationary lyrics page on every 50 ms tick.
                if projection.surface.is_none()
                    && page.mv_surface.is_none()
                    && !page.model.mv_enabled
                    && !chrome_changed
                    && page.movie_animating == projection.advancing
                    && page.model.mv_chrome_revealed == shown
                    && page.model.movie == projection.controls
                    && page.model.mv_mode == projection.mode
                    && page.model.mv_original_audio == projection.wanted
                {
                    return;
                }
                page.movie_animating = projection.advancing;
                page.model.mv_chrome_revealed = shown;
                page.model.movie = projection.controls;
                page.model.mv_mode = projection.mode;
                page.model.mv_original_audio = projection.wanted;
                page.model.mv_enabled = projection.surface.is_some();
                page.mv_surface = projection.surface;
                cx.notify();
            });
            if let Some(note) = projection.notice {
                self.report_error(note, cx);
            }
        }
    }

    fn tick_audio_presentation(
        &mut self,
        rt: &Arc<TwilightRuntime>,
        playback: Option<&twilight_core::PlaybackCoordinatorState>,
        now: Instant,
        telemetry_due: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let geometry =
            twilight_shell::player_bar::resolve_player_bar_geometry(&self.shell.read(cx).model);
        let own_chrome = self.shell.read(cx).model.window.page_owns_chrome;
        let reserve = if geometry.presentation.hidden || own_chrome {
            0.
        } else if geometry.presentation.auto_hide && !self.shell.read(cx).model.auto_hide_revealed {
            // The spectrum stays on screen while the controls are tucked away.
            geometry.visualizer_stage_height_px
        } else {
            geometry.bounds.height
        };
        self.playing_music
            .update(cx, |p, _| p.set_bar_reserve(reserve, geometry.visualizer_stage_height_px > 0.));
        let playing_stage = self.playing_music.read(cx);
        let stage_visible = self.shell.read(cx).model.window.immersive;
        let stage_visualizer = stage_visible && playing_stage.model.visualizer_open;
        let stage_reacts = stage_visible
            && !stage_visualizer
            && !own_chrome
            && playing_stage.stage.backdrop == twilight_core::NowPlayingBackground::Fluid
            && playing_stage.stage.full_motion
            && playing_stage.stage.fluid.audio_reactive
            && playing_stage.model.is_playing;
        let analyzer_running = stage_visualizer
            && playing_stage.instrument_visible()
            && playing_stage.model.is_playing;
        let compact_visible =
            window.is_visible() && reserve > 0. && geometry.visualizer_stage_height_px > 0.;
        let playing = playback.map_or(playing_stage.model.is_playing, |state| {
            state.clock.state == PlaybackTransportState::Playing
        });
        let spectrum_mode = audio_presentation::SpectrumMode::for_demand(
            playing,
            analyzer_running && window.is_visible(),
            self.dynamic_island_win.is_some(),
            (stage_reacts && window.is_visible()) || compact_visible,
        );
        if stage_visualizer && !analyzer_running && self.playing_music.read(cx).instrument_active()
        {
            self.playing_music.update(cx, |p, cx| {
                p.pause_instrument();
                cx.notify()
            });
        }
        let hifi_open = self.shell.read(cx).model.hifi.open && window.is_visible();
        if !hifi_open {
            self.last_output_stage_poll = None;
            self.observed_output_stage = None;
        }
        let poll_stage = hifi_open
            && self
                .last_output_stage_poll
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(500));
        let casting = rt.app().playback().is_managed_cast();
        if !casting {
            self.cast_playback_info = None;
            self.last_cast_info_poll = None;
        }
        let poll_cast = casting
            && self
                .last_cast_info_poll
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(500));
        let sampling = spectrum_mode != audio_presentation::SpectrumMode::Off;
        let occurrence = sampling
            .then(|| self.shell.read(cx).model.queue.selected_entry_id.clone())
            .flatten();
        let clock_epoch = playback.map(|state| state.clock.epoch).or_else(|| {
            rt.app().playback().try_visualization_epoch(occurrence.as_deref()?)
        });
        let demand = audio_presentation::Demand {
            spectrum: spectrum_mode,
            occurrence,
            clock_epoch,
        };
        if self.spectrum_presented.as_ref().is_some_and(|last| {
            !sampling || last.occurrence != demand.occurrence
                || (clock_epoch.is_some() && last.clock_epoch != clock_epoch)
        }) {
            self.spectrum_presented = None;
            self.island_spectrum_analyzer = None;
            self.last_island_spectrum_at = None;
            self.island_wave_energies = [0.; 6];
            if self.playing_music.read(cx).stage.energy != 0. {
                self.playing_music.update(cx, |page, cx| {
                    page.stage.energy = 0.;
                    cx.notify();
                });
            }
            self.shell.update(cx, |shell, cx| {
                let playback = &mut shell.model.playback;
                playback.spectrum.clear();
                playback.waveform.clear();
                if compact_visible {
                    cx.notify();
                }
            });
        }
        let sample = self
            .audio_presentation
            .as_mut()
            .and_then(|audio| audio.take_sample());
        let mut spectrum = None;
        if let Some(sample) = sample {
            self.spectrum_lease_active = sample.lease_active;
            if hifi_open && sample.polled_output_stage {
                self.observed_output_stage = sample.output_stage;
            }
            if casting && sample.polled_cast {
                self.cast_playback_info = sample.cast_playback_info;
            }
            if clock_epoch.is_some() && sample.demand == demand {
                spectrum = sample.spectrum;
                if spectrum.is_some() {
                    self.spectrum_presented = Some(sample.demand);
                }
            }
        }
        if !self.audio_presentation_suspended
            && ((sampling && clock_epoch.is_some())
                || (!sampling && self.spectrum_lease_active)
                || poll_stage
                || poll_cast)
        {
            let audio = self
                .audio_presentation
                .get_or_insert_with(|| audio_presentation::AudioPresentation::new(rt.clone(), cx));
            if audio.request(demand, poll_stage, poll_cast) {
                if poll_stage {
                    self.last_output_stage_poll = Some(now);
                }
                if poll_cast {
                    self.last_cast_info_poll = Some(now);
                }
            }
        }
        if let Some(vis) = spectrum {
            let full_spectrum: Vec<f32> = vis.spectrum.iter().map(|&v| v as f32).collect();
            let spec: Vec<f32> = if full_spectrum.len() > 256 {
                (0..256)
                    .map(|i| full_spectrum[i * full_spectrum.len() / 256])
                    .collect()
            } else {
                full_spectrum.iter().take(256).copied().collect()
            };
            let wave: Vec<f32> = vis.waveform.iter().take(256).map(|&v| v as f32).collect();
            if spectrum_mode == audio_presentation::SpectrumMode::Island {
                if vis.sample_rate > 0
                    && self
                        .island_spectrum_analyzer
                        .as_ref()
                        .is_none_or(|analyzer| {
                            (analyzer.sample_rate() - vis.sample_rate as f64).abs() > 0.5
                        })
                {
                    self.island_spectrum_analyzer =
                        Some(twilight_windows::apple_wave::SpectrumAnalyzer::new(
                            6,
                            vis.sample_rate as f64,
                        ));
                    self.last_island_spectrum_at = None;
                }
                if let Some(analyzer) = self.island_spectrum_analyzer.as_mut() {
                    if vis.oscilloscope.len() >= 2048 {
                        let pcm: Vec<f32> = vis.oscilloscope.iter().map(|&v| v as f32).collect();
                        analyzer.push_samples(&pcm);
                    }
                    let dt = self
                        .last_island_spectrum_at
                        .map(|last| now.duration_since(last).as_secs_f64())
                        .unwrap_or(1.0 / 60.0)
                        .clamp(0.001, 0.2);
                    self.last_island_spectrum_at = Some(now);
                    let energies = analyzer.step(dt);
                    for (index, energy) in self.island_wave_energies.iter_mut().enumerate() {
                        *energy = energies.get(index).copied().unwrap_or(0.0) as f32;
                    }
                }
            } else if spectrum_mode == audio_presentation::SpectrumMode::Analyzer
                && !vis.visualizer_bars.is_empty()
            {
                let analyzer_bars: Vec<f32> =
                    vis.visualizer_bars.iter().map(|&v| v as f32).collect();
                self.island_wave_energies =
                    twilight_windows::apple_wave::band_energies_from_visualizer_bars(
                        &analyzer_bars,
                        vis.sample_rate,
                    );
            }
            if stage_reacts || stage_visualizer {
                self.playing_music.update(cx, |p, cx| {
                    p.stage.energy = if stage_reacts {
                        twilight_gpu_fx::extract_low_frequency_energy(&spec, vis.sample_rate)
                    } else {
                        0.
                    };
                    if stage_visualizer {
                        if analyzer_running && vis.active && vis.tap_status != "synthetic-fallback"
                        {
                            p.instrument_signal(
                                vis.sample_rate,
                                &vis.visualizer_bars,
                                &vis.waveform,
                                vis.peak_db,
                                vis.rms_db,
                                vis.lufs_momentary,
                            );
                        } else {
                            p.stop_instrument();
                        }
                    }
                    cx.notify();
                });
            }
            self.shell.update(cx, |sh, cx| {
                if sh.model.playback.spectrum != spec || sh.model.playback.waveform != wave {
                    sh.model.playback.spectrum = spec;
                    sh.model.playback.waveform = wave;
                    if compact_visible {
                        cx.notify();
                    }
                }
            });
        }
        if telemetry_due {
            self.project_telemetry(rt, playback, casting, stage_visualizer, cx);
        }
    }

    fn project_telemetry(
        &mut self,
        rt: &TwilightRuntime,
        playback: Option<&twilight_core::PlaybackCoordinatorState>,
        casting: bool,
        stage_visualizer: bool,
        cx: &mut Context<Self>,
    ) {
        let loudness_progress = {
            let m = &self.local_pages.read(cx).model.maintenance;
            m.loudness_running
                .then_some((m.loudness_completed, m.loudness_total))
        };
        if loudness_progress != self.last_loudness_progress {
            self.last_loudness_progress = loudness_progress;
            self.cached_waveform_peaks = None;
            crate::desktop_session::request(
                cx,
                SessionCommand::SetLoudnessProgress(loudness_progress),
            );
        }
        self.sync_dsp_deck(cx);
        self.observe_release_tags(cx);
        self.observe_release_panel(cx);
        self.observe_task_archive(cx);
        self.observe_metadata_consent(cx);
        self.observe_wizard(cx);
        self.observe_album_preview(cx);
        let settings = rt.app().settings().shared_snapshot();
        let settings_open = self.shell.read(cx).model.active_tool == Some(TitleBarTool::Settings);
        if settings_open
            || self
                .projected_settings
                .as_ref()
                .is_none_or(|s| !Arc::ptr_eq(s, &settings))
        {
            self.refresh_settings_projection();
            self.projected_settings = Some(settings);
        }
        let entry = playback.and_then(|s| s.window.as_ref()?.current.as_ref());
        let occurrence = entry.map(|e| e.entry_id.as_str());
        let observed = rt
            .app()
            .playback()
            .observed_native_playback_info(occurrence);
        let info = if casting {
            self.cast_playback_info.as_ref()
        } else {
            observed.as_deref()
        };
        if playback.is_some()
            && !rt.app().playback().audio_recovery_state().busy()
            && let Some(info) = info
        {
            let out = &info.output_info;
            if settings_open && let Ok(mut state) = self.shared.lock() {
                crate::playback_settings::project_runtime(
                    &info,
                    &mut state.settings_workspace.playback,
                );
            }
            let track = entry.and_then(|e| e.track.as_ref());
            let data = self.projected_snapshot.as_ref();
            let field = |k: &str| data.and_then(|s| s[k].as_str()).unwrap_or("");
            let number = |k: &str| data.and_then(|s| s[k].as_i64());
            if stage_visualizer
                && !info.source.is_empty()
                && [
                    track.map(|t| t.portable_path.as_str()).unwrap_or(""),
                    field("filePath"),
                    field("streamUrl"),
                ]
                .iter()
                .any(|s| {
                    !s.is_empty()
                        && (info.source == *s
                            || info
                                .source
                                .replace('\\', "/")
                                .eq_ignore_ascii_case(&s.replace('\\', "/")))
                })
            {
                self.playing_music.update(cx, |p, _| {
                    let mut meta = p.instrument_metadata().clone();
                    if let Some(bpm) = entry
                        .and_then(|e| rt.app().playback().recording_bpm(&e.track_id, &info.source))
                    {
                        meta.metadata_bpm = Some(bpm);
                    }
                    if info.source_sample_rate > 0 {
                        meta.rate = info.source_sample_rate;
                    }
                    if info.source_channels > 0 {
                        meta.channels = info.source_channels;
                    }
                    if info.bitrate > 0 {
                        meta.bitrate = info.bitrate;
                    }
                    if info.source_bit_depth > 0
                        && (info.codec.starts_with("pcm_")
                            || matches!(
                                info.codec.as_str(),
                                "flac" | "alac" | "ape" | "wavpack" | "tta" | "dsd" | "dst"
                            ))
                    {
                        meta.depth = info.source_bit_depth;
                    }
                    p.set_instrument_metadata(meta);
                });
            }
            let rate = if info.source_sample_rate > 0 {
                info.source_sample_rate
            } else {
                track
                    .and_then(|t| t.sample_rate)
                    .or_else(|| number("sampleRate"))
                    .unwrap_or(0)
                    .max(0) as u32
            };
            let bits = if info.source_bit_depth > 0 {
                info.source_bit_depth
            } else {
                track
                    .and_then(|t| t.bits_per_sample)
                    .or_else(|| number("bitDepth"))
                    .unwrap_or(0)
                    .max(0) as u32
            };
            let bps = if info.bitrate > 0 {
                info.bitrate
            } else {
                track
                    .and_then(|t| t.bitrate)
                    .or_else(|| number("bitrate"))
                    .unwrap_or(0)
                    .max(0) as u64
            };
            let format = track
                .map(|t| t.codec.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| field("format"));
            let codec = if !info.codec.is_empty() {
                info.codec.as_str()
            } else if !format.is_empty() {
                format
            } else {
                "PCM"
            }
            .to_ascii_uppercase();
            let provider = track
                .map(|t| t.source.as_str())
                .unwrap_or_else(|| field("source"));
            let has_track = entry.is_some();
            let live = self.shell.read(cx).model.hifi.open.then(|| {
                let settings = rt.app().settings().shared_snapshot();
                (
                    settings,
                    self.observed_output_stage.as_ref(),
                    rt.app().resolved_locale(),
                )
            });
            self.shell.update(cx, |sh, _| {
                let h = &mut sh.model.hifi;
                h.sample_rate_hz = if has_track { rate } else { 0 };
                h.bit_depth = if has_track { bits as u16 } else { 0 };
                h.bitrate_kbps = if has_track {
                    (bps.saturating_add(500) / 1000).min(u32::MAX as u64) as u32
                } else {
                    0
                };
                h.source_label = if !has_track {
                    "—"
                } else if provider.is_empty() || provider == "local" {
                    "本地库"
                } else {
                    provider
                }
                .into();
                h.source_tier =
                    source_quality_tier(has_track, &codec, format, rate, bits, bps).into();
                h.codec = if has_track { codec } else { "—".into() };
                h.playback_rate = if info.playback_rate > 0. {
                    info.playback_rate
                } else {
                    1.
                };
                sh.model.hifi.exclusive_mode = out.exclusive;
                sh.model.hifi.output_released = out.output_released;
                if let Some(target) = rt.cast_target_label() {
                    sh.model.hifi.output_backend = "Cast".into();
                    sh.model.hifi.output_device = target;
                } else {
                    if !out.actual_backend.is_empty() {
                        sh.model.hifi.output_backend = out.actual_backend.clone();
                    }
                    if !out.actual_device_name.is_empty() {
                        sh.model.hifi.output_device = out.actual_device_name.clone();
                    }
                }
                if out.latency_ms > 0.0 {
                    sh.model.hifi.output_latency_text = format!("{:.1} ms", out.latency_ms);
                }
                sh.model.hifi.gapless_active = info.gapless_active;
                sh.model.hifi.dsp_active = info.dsp_active;
                if let Some((settings, stage, locale)) = &live {
                    let rq = serde_json::to_value(settings.audio_processing.resampler_quality)
                        .unwrap_or_default();
                    sh.model.hifi.project_signal(
                        &info,
                        format,
                        &settings.audio_processing,
                        settings.audio_exclusive_mode,
                        *locale,
                        *stage,
                        rq.as_str().unwrap_or("native"),
                    );
                }
            });
            if let Ok(mut g) = self.shared.lock() {
                g.dsp_workspace.output_stage.actual_sample_rate_hz =
                    (out.actual_sample_rate > 0).then_some(out.actual_sample_rate);
                if info.source_sample_rate > 0 {
                    g.dsp_workspace.output_stage.source_sample_rate_hz =
                        Some(info.source_sample_rate);
                }
            }
        }
    }
}
