use super::*;

/// Only installed by the screenshot tour. The preview source boots after route entry.
#[derive(Default)]
pub(super) struct PreviewFrame(pub Option<Result<(), String>>);
impl gpui::Global for PreviewFrame {}

impl TwilightDesktopApp {
    pub(super) fn spawn_screenshot_tour(
        &self,
        out_dir: PathBuf,
        scenes: &'static [TourSceneSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak_app, cx| {
            // Allow initial window layout & DX11 surface creation to settle cleanly.
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;

            if let Err(err) = fs::create_dir_all(&out_dir) {
                tracing::error!(
                    "Failed to create tour output dir {}: {err}",
                    out_dir.display()
                );
                let _ = cx.update(|_, app| app.quit());
                return;
            }

            let mut failures = Vec::new();

            for (idx, spec) in scenes.iter().enumerate() {
                let needs_preview = matches!(spec.id, TourSceneId::AppearanceAdjust | TourSceneId::ThemeStudio | TourSceneId::ThemeWorkshop);
                let applied = weak_app.update_in(cx, |app, win, cx| {
                    if needs_preview {
                        cx.set_global(PreviewFrame::default());
                    }
                    app.apply_tour_scene(spec.id, win, cx);
                    cx.notify();
                });
                if let Err(error) = applied {
                    failures.push(format!("{}: scene setup failed: {error}", spec.filename));
                    break;
                }

                // Give asset decodes and companion windows a frame to start.
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let _ = weak_app.update_in(cx, |app, _win, cx| {
                    app.sync_secondary_windows(cx);
                    cx.notify();
                });
                let settle_ms = match spec.target {
                    TourCaptureTarget::MainWindow => 180,
                    TourCaptureTarget::DynamicIslandWindow => 620,
                    _ => 240,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(settle_ms))
                    .await;

                if needs_preview {
                    let deadline = std::time::Instant::now() + Duration::from_secs(8);
                    loop {
                        let status = weak_app.update_in(cx, |_, _, cx| {
                            let status = cx.global::<PreviewFrame>().0.clone();
                            if status.is_none() { cx.notify(); }
                            status
                        });
                        match status {
                            Ok(Some(Ok(()))) => break,
                            Ok(None) if std::time::Instant::now() < deadline => {
                                cx.background_executor().timer(Duration::from_millis(32)).await;
                            }
                            other => {
                                failures.push(format!("{}: preview not ready: {other:?}", spec.filename));
                                break;
                            }
                        }
                    }
                }

                let out_path = out_dir.join(spec.filename);
                let target = weak_app.update_in(cx, |app, win, cx| {
                    #[cfg(windows)]
                    return app.resolve_tour_target_hwnd_raw(spec.target, win, cx);
                    #[cfg(unix)]
                    app.tour_frame(spec.target, win, cx)
                });
                match target {
                    Ok(Ok(frame)) => {
                        let out_clone = out_path.clone();
                        let cap_res = cx
                            .background_executor()
                            .spawn(async move {
                                #[cfg(windows)]
                                return capture_hwnd_raw_to_png(frame, &out_clone);
                                #[cfg(unix)]
                                {
                                    let stats = crate::capture::validate_non_blank_rgba(
                                        frame.as_raw(), frame.width(), frame.height(), false,
                                    )?;
                                    frame.save(out_clone)?;
                                    Ok::<_, anyhow::Error>(stats)
                                }
                            })
                            .await;
                        match cap_res {
                            Ok(stats) => {
                                info!(
                                    scene = idx + 1,
                                    file = spec.filename,
                                    width = stats.width,
                                    height = stats.height,
                                    non_black = stats.non_black_pixels,
                                    alpha_upgraded = stats.alpha_upgraded,
                                    "Captured tour scene"
                                );
                            }
                            Err(err) => {
                                tracing::error!("Capture error on {}: {err}", spec.filename);
                                failures.push(format!("{}: {err}", spec.filename));
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::error!("Window capture failed on {}: {err}", spec.filename);
                        failures.push(format!("{}: {err}", spec.filename));
                    }
                    Err(err) => {
                        failures.push(format!("{}: update error {err}", spec.filename));
                        break;
                    }
                }
            }

            let _ = weak_app.update_in(cx, |app, _win, cx| {
                app.close_all_companion_windows(cx);
            });
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;

            if !failures.is_empty() {
                tracing::error!("Screenshot tour completed with failures: {:?}", failures);
            } else {
                info!(
                    count = scenes.len(),
                    dir = %out_dir.display(),
                    "Screenshot tour completed 100% cleanly"
                );
            }

            let _ = cx.update(|_, app| {
                app.quit();
            });
        })
        .detach();
    }

    #[cfg(unix)]
    fn tour_frame(&self, target: TourCaptureTarget, window: &Window, cx: &mut Context<Self>) -> anyhow::Result<image::RgbaImage> {
        match target {
            TourCaptureTarget::MainWindow => window.render_to_image(),
            TourCaptureTarget::MiniPlayerWindow => self.mini_player_win.as_ref()
                .ok_or_else(||anyhow::anyhow!("mini player is not open"))?
                .update(cx, |_, w, _| w.render_to_image())?,
            TourCaptureTarget::DesktopLyricsWindow => self.desktop_lyrics_win.as_ref()
                .ok_or_else(||anyhow::anyhow!("desktop lyrics are not open"))?
                .update(cx, |_, w, _| w.render_to_image())?,
            TourCaptureTarget::DynamicIslandWindow => self.dynamic_island_win.as_ref()
                .ok_or_else(||anyhow::anyhow!("dynamic island is not open"))?
                .update(cx, |_, w, _| w.render_to_image())?,
        }
    }

    #[cfg(windows)]
    fn resolve_tour_target_hwnd_raw(
        &self,
        target: TourCaptureTarget,
        main_window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<isize> {
        #[cfg(target_os = "windows")]
        {
            let hwnd = match target {
                TourCaptureTarget::MainWindow => extract_window_hwnd(main_window)
                    .ok_or_else(|| anyhow::anyhow!("missing main window HWND"))?,
                TourCaptureTarget::MiniPlayerWindow => {
                    let handle = self
                        .mini_player_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("MiniPlayer window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("MiniPlayer HWND unavailable"))?
                }
                TourCaptureTarget::DesktopLyricsWindow => {
                    let handle = self
                        .desktop_lyrics_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("DesktopLyrics window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("DesktopLyrics HWND unavailable"))?
                }
                TourCaptureTarget::DynamicIslandWindow => {
                    let handle = self
                        .dynamic_island_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("DynamicIsland window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("DynamicIsland HWND unavailable"))?
                }
            };
            Ok(hwnd.0 as isize)
        }
    }

    /// Configures the deterministic visual state for a single tour scene.
    pub fn apply_tour_scene(
        &mut self,
        scene: TourSceneId,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            scene,
            TourSceneId::MiniPlayer | TourSceneId::DesktopLyrics | TourSceneId::DynamicIsland
        ) {
            self.close_all_companion_windows(cx);
        }

        // Reset overlays / drawers cleanly between scenes.
        self.dialogs_host.update(cx, |dh, _| {
            dh.model.active_dialog = None;
            dh.model.task_center_open = false;
            dh.model.experience_flyout_open = false;
            dh.model.tasks = self.seed_bundle.dialogs.tasks.clone();
        });
        if scene != TourSceneId::EmptyHome {
            self.local_pages.update(cx, |lp, _| {
                lp.model.home_page_mode = twilight_core::HomePageMode::Local;
                lp.model.tracks = self.seed_bundle.local_pages.tracks.clone();
                lp.model.albums = self.seed_bundle.local_pages.albums.clone();
                lp.model.artists = self.seed_bundle.local_pages.artists.clone();
                lp.model.recent_tracks = self.seed_bundle.local_pages.recent_tracks.clone();
                lp.model.total_library_tracks = self.seed_bundle.local_pages.total_library_tracks;
                lp.model.total_library_duration_sec =
                    self.seed_bundle.local_pages.total_library_duration_sec;
                lp.model.active_track_id = self.seed_bundle.local_pages.active_track_id.clone();
                lp.model.search_query.clear();
            });
            self.shell.update(cx, |sh, _| {
                sh.model.playback = self.seed_bundle.shell_playback.clone();
            });
        }
        self.shell.update(cx, |sh, _| {
            sh.model.queue.open = false;
            sh.model.hifi.open = false;
            sh.model.volume_drawer_open = false;
            sh.model.notifications_open = false;
            sh.model.window.immersive = false;
            sh.model.window.has_player_bar = true;
            sh.model.active_tool = None;
            sh.model.player_bar_mode = PlayerBarMode::Standard;
        });
        self.set_playing_page_open(false, cx);

        let mut theme_mode = ThemeMode::Dark;
        let mut preset = BuiltInThemePresetId::TwilightEchoDefault;
        let mut menu_open = false;

        match scene {
            TourSceneId::HomeDark => {
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::HomeLight => {
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::HomeSidebarOpen => {
                menu_open = true;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::SongListTable => {
                self.navigate_to_page("allSongs", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                });
            }
            TourSceneId::AlbumsGrid => {
                self.navigate_to_page("albums", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::AlbumGrid;
                });
            }
            TourSceneId::Artists => {
                self.navigate_to_page("artists", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::ArtistGrid;
                });
            }
            TourSceneId::PlayingMusicLyrics => {
                self.set_playing_page_open(true, cx);
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.position_sec = 7.0;
                    m.visualizer_open = false;
                    m.customizer_open = false;
                    m.mv_enabled = false;
                    pm.update_model(m, true);
                });
            }
            TourSceneId::HifiDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = true;
                });
            }
            TourSceneId::QueueDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = true;
                });
            }
            TourSceneId::DspRack => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::DspRack;
                }
            }
            TourSceneId::Equalizer => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                    guard.dsp_workspace.eq_mode = EqMode::Graphic;
                }
            }
            TourSceneId::AppearanceAdjust => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Adjust;
                    guard.appearance_workspace.active_part = AppearancePartId::Overview;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::ThemeStudio => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                    guard.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::ThemeWorkshop => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Workshop;
                    guard.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::Settings => {
                menu_open = true;
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
            }
            TourSceneId::Plugins => {
                menu_open = true;
                self.navigate_to_page("plugins", cx);
                self.set_active_tool(Some(TitleBarTool::Plugins), cx);
            }
            TourSceneId::StreamingHome => {
                self.navigate_to_page("streaming-home", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.streaming.active_tab = StreamingTab::Home;
                }
            }
            TourSceneId::NetworkSources => {
                self.navigate_to_page("network", cx);
            }
            TourSceneId::RadioPodcast => {
                self.navigate_to_page("radio", cx);
            }
            TourSceneId::Zones => {
                self.navigate_to_page("zones", cx);
                self.set_active_tool(Some(TitleBarTool::Zones), cx);
            }
            TourSceneId::Analytics => {
                self.navigate_to_page("analytics", cx);
            }
            TourSceneId::PresetAurora => {
                preset = BuiltInThemePresetId::AuroraReference;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetObsidian => {
                preset = BuiltInThemePresetId::ObsidianGlass;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetPaper => {
                preset = BuiltInThemePresetId::PaperLight;
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetNeon => {
                preset = BuiltInThemePresetId::NeonGradient;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetStudio => {
                preset = BuiltInThemePresetId::StudioSplit;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetZen => {
                preset = BuiltInThemePresetId::ZenMinimal;
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::CommandPalette => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::CommandPalette);
                    dh.model.command_query = String::new();
                });
            }
            TourSceneId::ImportDialog => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::Import);
                });
            }
            TourSceneId::MiniPlayer => {
                self.navigate_to_page("local-home", cx);
                self.open_or_focus_mini_player(cx);
            }
            TourSceneId::DesktopLyrics => {
                self.close_mini_player(cx);
                self.open_or_focus_desktop_lyrics(cx);
            }
            TourSceneId::DynamicIsland => {
                self.close_desktop_lyrics(cx);
                self.open_or_focus_dynamic_island(cx);
            }
            TourSceneId::EmptyHome => {
                self.navigate_to_page("local-home", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.home_page_mode = twilight_core::HomePageMode::Auto;
                    lp.model.total_library_tracks = 0;
                    lp.model.total_library_duration_sec = 0.0;
                    lp.model.tracks.clear();
                    lp.model.albums.clear();
                    lp.model.artists.clear();
                    lp.model.active_track_id = None;
                });
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.track_id = None;
                    sh.model.playback.title.clear();
                    sh.model.playback.artist.clear();
                    sh.model.playback.cover_url = None;
                    sh.model.playback.position_sec = 0.0;
                    sh.model.playback.duration_sec = 0.0;
                });
            }
            TourSceneId::Playlists => {
                self.navigate_to_page("playlists", cx);
            }
            TourSceneId::Folders => {
                self.navigate_to_page("folders", cx);
            }
            TourSceneId::Genres => {
                self.navigate_to_page("genres", cx);
            }
            TourSceneId::Recent => {
                self.navigate_to_page("recent", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.recent_tracks.clear();
                });
            }
            TourSceneId::Search => {
                self.navigate_to_page("search", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.streaming.search_query.clear();
                }
            }
            TourSceneId::Discover => {
                self.navigate_to_page("discover", cx);
            }
            TourSceneId::MyLibrary => {
                self.navigate_to_page("library", cx);
            }
            TourSceneId::Cloud => {
                self.navigate_to_page("cloud", cx);
            }
            TourSceneId::VolumeDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.volume_drawer_open = true;
                });
            }
            TourSceneId::TaskCenter => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.tasks.clear();
                    dh.model.task_center_open = true;
                });
                self.shell.update(cx, |sh, _| {
                    sh.model.notifications_open = true;
                });
            }
            TourSceneId::LoginDialog => {
                self.navigate_to_page("login", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.login.disclaimer_accepted = false;
                    guard.login.selected_provider_id = Some("ncm-provider".into());
                }
            }
            TourSceneId::DspOverview => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Overview;
                }
            }
            TourSceneId::EqParametric => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                    guard.dsp_workspace.eq_mode = EqMode::Parametric;
                }
            }
            TourSceneId::DspOutput => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Output;
                }
            }
            TourSceneId::DspLibrary => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Library;
                }
            }
            TourSceneId::SettingsGeneral => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::General;
                }
            }
            TourSceneId::SettingsAppearance => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Appearance;
                }
            }
            TourSceneId::SettingsPlayback => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Playback;
                }
            }
            TourSceneId::SettingsLyrics => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Lyrics;
                }
            }
        }

        // These scenes exercise three different tabs of the classic editor. The
        // Nova editor is a separate view and does not reflect active_tab.
        if matches!(scene, TourSceneId::AppearanceAdjust | TourSceneId::ThemeStudio | TourSceneId::ThemeWorkshop)
            && let Ok(mut state) = self.shared.lock()
        {
            state.appearance_classic = true;
        }
        self.apply_theme_and_menu(preset, theme_mode, menu_open, cx);
        self.sync_shell_chrome(cx);
    }
}
