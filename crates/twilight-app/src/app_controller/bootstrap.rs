use super::*;

impl TwilightDesktopApp {
    /// Creates either interactive desktop mode (`tour_out_dir = None`) or deterministic
    /// 32-scene capture tour mode (`tour_out_dir = Some(...)`).
    pub fn new(tour_out_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_tour_mode(tour_out_dir, false, window, cx)
    }

    /// Creates desktop app with optional standard (32-scene) or extended (20-scene) capture tour.
    pub fn new_with_tour_mode(
        tour_out_dir: Option<PathBuf>,
        extra_tour: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tour = tour_out_dir.as_ref().map(|_| {
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("twilight-gpui-tour-{pid}-{}", now_epoch_ms()));
            let covers = TourCoverAssets::generate_in(&dir.join("covers")).unwrap_or_default();
            (covers, TourTempGuard(Some(dir)))
        });
        let app = Self::build_session(tour, window, cx);
        if let Some(out_dir) = tour_out_dir {
            let scenes = if extra_tour { EXTRA_TOUR_SCENES } else { TOUR_SCENES };
            app.spawn_screenshot_tour(out_dir, scenes, window, cx);
        }
        app
    }

    pub(super) fn build_session(
        tour: Option<(TourCoverAssets, TourTempGuard)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_tour_mode = tour.is_some();
        ActiveThemeState::init_global(cx);
        if is_tour_mode {
            ActiveThemeState::update_global(cx, |theme| {
                theme.set_preset(BuiltInThemePresetId::TwilightEchoDefault);
                theme.set_mode(ThemeMode::Dark, true);
            });
        }
        let theme_mode = ActiveThemeState::global(cx).mode;
        let preset_id = match ActiveThemeState::global(cx).selection {
            twilight_theme::ThemeSelection::Builtin { id } => id,
            _ => BuiltInThemePresetId::TwilightEchoDefault,
        };

        let (tour_covers, tour_guard) =
            tour.unwrap_or_else(|| (TourCoverAssets::default(), TourTempGuard(None)));
        let mut bundle = if is_tour_mode {
            build_seeded_state_bundle(&tour_covers)
        } else {
            build_production_state_bundle()
        };
        let event_queue: SharedEventQueue = Arc::default();
        let context = (!is_tour_mode)
            .then(|| cx.try_global::<SessionContext>().cloned())
            .flatten();
        let runtime = context.as_ref().and_then(|context| context.runtime.clone());
        let locale = runtime
            .as_ref()
            .map(|rt| rt.app().resolved_locale())
            .unwrap_or_default();
        let event_queue = context
            .as_ref()
            .map(|context| context.events.clone())
            .unwrap_or(event_queue);
        let mut runtime_error = context
            .as_ref()
            .and_then(|context| context.startup_error.clone());
        if let Some(rt) = &runtime {
            if let Err(error) = populate_library(rt, &mut bundle.local_pages) {
                runtime_error = Some(format!("读取曲库失败：{error}"));
            }
            settings_controller::project_settings(rt, &mut bundle.settings_workspace);
            bundle.local_pages.home_page_mode = rt.app().settings().snapshot().home_page_mode;
        }

        let views = PageViews::new(&bundle, &runtime, &event_queue, locale, is_tour_mode, cx);
        if !is_tour_mode {
            views.attach_nova_studio(&runtime, &event_queue, cx);
        }
        let mut shell_view =
            views.create_shell(&bundle, context.as_ref(), &event_queue, locale, cx);
        let q = event_queue.clone();
        let lyric_deck = cx.new(|_| {
            crate::lyric_deck::Deck::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::LyricDeck(s))),
            )
        });
        shell_view.hifi_lyrics = Some(lyric_deck.clone().into());
        let q = event_queue.clone();
        let output_extras = cx.new(|_| {
            crate::hifi_profiles::OutputExtras::new(
                runtime.clone(),
                Arc::new(move || push_event(&q, AppEvent::ProfileRouteChanged)),
            )
        });
        if !is_tour_mode && runtime.is_some() {
            shell_view.output_extras = Some(output_extras.clone().into());
        }
        let shell = cx.new(|_| shell_view);
        views
            .provider_library
            .update(cx, |page, _| page.attach_shell(shell.downgrade()));
        views
            .discovery_pages
            .update(cx, |page, _| page.attach_shell(shell.downgrade()));
        lyric_deck.update(cx, |d, _| d.shell = Some(shell.downgrade()));

        let initial_track_index = bundle.shell_queue.current_index.unwrap_or(0);
        if std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE").is_some()
            && std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
        {
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        }
        let mut app = Self {
            focus_handle: cx.focus_handle(),
            keyboard_focus: false,
            shell,
            local_pages: views.local_pages,
            artist_profile: views.artist_profile,
            provider_library: views.provider_library,
            provider_accounts: views.provider_accounts,
            discovery_pages: views.discovery_pages,
            cloud_library: views.cloud_library,
            external_detail: views.external_detail,
            external_import: views.external_import,
            playing_music: views.playing_music,
            lyric_editor: None,
            lyric_deck,
            dialogs_host: views.dialogs_host,
            shared: views.shared,
            event_queue: event_queue.clone(),
            runtime,
            dsp_draft: None,
            dsp_deck: Default::default(),
            manual_members: Default::default(),
            rhine: Default::default(),
            sdk_collection: None,
            sdk_focus_pending: false,
            sdk_return_focus: None,
            output_extras,
            output_extras_open: false,
            output_extras_watching: false,
            settings_audio_visible: false,
            scan_updates: None,
            catalog_updates: None,
            audit_path: std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE")
                .filter(|_| std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some())
                .map(PathBuf::from),
            last_audit: String::new(),
            library_view: None,
            playlist_view: None,
            playlist_picker: None,
            playlist_tools: None,
            track_context: None,
            track_context_request: 0,
            playing_lyrics: Default::default(),
            lyric_read_task: None,
            movie: Default::default(),
            cinema: Default::default(),
            album_actions: Default::default(),
            album_rating: Default::default(),
            inspector_rating: Default::default(),
            recording_personal: Default::default(),
            album_preview: Default::default(),
            versions: Default::default(),
            release: Default::default(),
            archive: Default::default(),
            consent: Default::default(),
            wizard: Default::default(),
            welcome: Default::default(),
            playlist_create_tracks: Vec::new(),
            playlist_edit_target: None,
            playlist_create_request: 0,
            workspace_request: 0,
            palette_request: 0,
            palette_playlists_request: 0,
            palette_cancel: None,
            palette_song_page: None,
            network_session: Default::default(),
            search_request: 0,
            search_sources: vec![
                crate::search_page::SourceChoice::builtin("all", "全部音源"),
                crate::search_page::SourceChoice::builtin("local", "本地音乐"),
            ],
            search_cancel: None,
            search_removal_hidden: None,
            search_song_page: None,
            search_collections: None,
            search_detail: None,
            search_detail_offsets: Vec::new(),
            search_metadata_origins: Vec::new(),
            workspace_cancel: None,
            playlist_create_cancel: None,
            runtime_error: None,
            notice_store: Default::default(),
            audio_presentation: None,
            audio_commands: audio_commands::AudioCommands::after(
                context
                    .as_ref()
                    .map_or(0, |context| context.audio_lane.latest()),
            ),
            audio_lane: context
                .as_ref()
                .map(|context| context.audio_lane.clone())
                .unwrap_or_default(),
            audio_presentation_suspended: false,
            spectrum_lease_active: false,
            spectrum_presented: None,
            observed_output_stage: None,
            last_output_stage_poll: None,
            cast_playback_info: None,
            last_cast_info_poll: None,
            active_track_index: initial_track_index,
            seed_bundle: bundle,
            tour_covers,
            _tour_temp_guard: tour_guard,
            is_tour_mode,
            search_library_target: None,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            last_browser_history: [None; 2],
            removal: Default::default(),
            removal_return_focus: None,
            muted_restore_volume: None,
            theme_mode,
            preset_id,
            mini_player_win: None,
            desktop_lyrics_win: None,
            dynamic_island_win: None,
            island_wave_energies: [0.0; 6],
            island_spectrum_analyzer: None,
            last_island_spectrum_at: None,
            main_display: window.display(cx).map(|d| d.id()),
            home_signal: Default::default(),
            last_tick: Instant::now(),
            last_telemetry_poll: Instant::now(),
            projected_entry: None,
            projected_snapshot: None,
            projected_has_duration: false,
            playback_stale: false,
            projected_settings: None,
            projected_artwork_revision: None,
            last_loudness_progress: None,
            cached_waveform_peaks: None,
            last_artwork_revision: 0,
            saved_playlist_epoch: 0,
            saved_playlist_cancel: None,
            local_domain: Default::default(),
            online_catalog: Default::default(),
            window_domain: Default::default(),
            dsp_domain: Default::default(),
            settings_domain: Default::default(),
            appearance_domain: Default::default(),
            plugins_domain: Default::default(),
            queue_playlist: Default::default(),
            queue_save_epoch: 0,
            ncm_playlist_draft: None,
            ncm_playlist_cancel: None,
        };

        if !is_tour_mode {
            app.start_interactive_session(context.as_ref(), window, cx);
        }
        app.sync_shell_chrome(cx);
        app.install_global_notice_bus(cx);
        app.sync_cast_deck_bridge(cx);
        if let Some(err) = runtime_error {
            app.report_error(err, cx);
        }
        app.spawn_background_ticker(window, cx);
        if !is_tour_mode {
            window.focus(&app.focus_handle, cx);
            app.focus_welcome(window, cx);
        }
        app
    }

    fn start_interactive_session(
        &mut self,
        context: Option<&SessionContext>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.observe_window_bounds(window, |app, w, cx| {
            app.main_display = w.display(cx).map(|d| d.id());
        })
        .detach();
        self.hydrate_appearance_from_runtime(cx);
        cx.observe_window_appearance(window, |app, w, cx| {
            let dark = matches!(
                w.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            if cx.global::<ActiveThemeState>().system_is_dark != dark {
                ActiveThemeState::update_global(cx, |t| t.system_is_dark = dark);
                let sel = cx.global::<ActiveThemeState>().selection.clone();
                let prof = cx.global::<ActiveThemeState>().user_profile.clone();
                app.apply_theme_selection(
                    sel,
                    prof,
                    app.theme_mode,
                    app.shell.read(cx).model.menu_open,
                    cx,
                );
                cx.notify();
            }
        })
        .detach();
        self.refresh_library_view(cx);
        let first_run = self.runtime.as_ref().is_some_and(|rt| {
            let s = rt.app().settings().snapshot();
            !s.onboarding_completed && s.library_folders.is_empty()
        });
        self.sync_frontend_edition(cx);
        // The welcome comes first on a fresh install and hands over to the wizard itself.
        let welcome = self.startup_welcome(first_run, window, cx);
        if first_run {
            if !welcome {
                self.open_onboarding(cx);
            }
        } else if self.runtime.as_ref().is_some_and(|rt| {
            matches!(
                rt.app().settings().snapshot().startup_home_page,
                twilight_core::settings::StartupHomePage::Streaming
            )
        }) {
            self.navigate_to_page("streaming-home", cx);
        }
        if context.is_some_and(|s| s.claim_startup_experience()) {
            self.plugins_domain.startup = self.runtime.as_ref().and_then(|rt| {
                let s = rt.app().settings().snapshot();
                (s.onboarding_completed || !s.library_folders.is_empty())
                    .then_some(s.startup_experience)
                    .flatten()
            });
        }
    }
}

struct PageViews {
    local_pages: Entity<LocalPagesView>,
    artist_profile: Entity<crate::artist_profile_controller::Profile>,
    provider_library: Entity<crate::provider_library::Library>,
    provider_accounts: Entity<crate::provider_accounts::Accounts>,
    discovery_pages: Entity<crate::discovery_pages::Pages>,
    cloud_library: Entity<crate::cloud_library::CloudLibrary>,
    external_detail: Entity<crate::external_import::Detail>,
    external_import: Entity<crate::external_import::Importer>,
    playing_music: Entity<PlayingMusicView>,
    dialogs_host: Entity<DialogsHostView>,
    shared: Arc<Mutex<RenderSharedState>>,
}

impl PageViews {
    fn new(
        bundle: &SeededStateBundle,
        runtime: &Option<Arc<TwilightRuntime>>,
        event_queue: &SharedEventQueue,
        locale: twilight_core::AppLocale,
        is_tour_mode: bool,
        cx: &mut Context<TwilightDesktopApp>,
    ) -> Self {
        let local_pages = {
            let q = event_queue.clone();
            let model = bundle.local_pages.clone();
            cx.new(|_| {
                let mut view = LocalPagesView::new(
                    model,
                    LocalPagesActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Local(a.clone()));
                    }),
                );
                view.online_runtime = runtime.clone();
                if let Some(rt) = runtime {
                    let covers = crate::library_projection::CoverResolver::new(rt);
                    view.online_artwork = Some(Arc::new(move |row, size| {
                        if size != twilight_core::ArtworkSize::Row {
                            return covers.picture(row, size);
                        }
                        let origin = covers.provider_reference(
                            row,
                            &[
                                "coverSmallSource",
                                "coverSmall",
                                "coverSource",
                                "cover",
                                "coverUrl",
                                "picUrl",
                            ],
                        )?;
                        covers.display(&origin, size)
                    }));
                }
                view.playlist_artwork = runtime.as_ref().map(|r| r.artwork().clone());
                view
            })
        };

        let playing_music = {
            let q = event_queue.clone();
            let model = bundle.playing_music.clone();
            cx.new(|_| {
                let mut page = PlayingMusicView::new(
                    model,
                    PlayingMusicActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Playing(a.clone()));
                    }),
                );
                page.stage.loader = Some(Arc::new(crate::cover_accent::fluid_cover));
                page.stage.drift_loader = Some(Arc::new(crate::cover_accent::drift_cover));
                page.stage.material_loader = Some(Arc::new(crate::playing_material::render));
                page
            })
        };

        let dialogs_host = {
            let q = event_queue.clone();
            let model = bundle.dialogs.clone();
            let palette_pages = build_palette_pages_for(locale);
            let palette_ctx = CommandPaletteContext {
                translator: Some(twilight_core::Translator::new(locale)),
                ..Default::default()
            };
            cx.new(|_| {
                DialogsHostView::new(
                    model,
                    DialogsActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Dialogs(a.clone()));
                    }),
                    palette_pages,
                    palette_ctx,
                )
            })
        };

        let mini_preferences = runtime
            .as_ref()
            .and_then(|r| mini_preferences::parsed(&r.app().settings().snapshot()).ok())
            .unwrap_or_default();
        let inline_callbacks =
            mini_preferences::editor_callbacks(runtime.clone(), event_queue.clone());
        let appearance_mini =
            cx.new(|_| InlineMiniEditor::new(mini_preferences.clone(), inline_callbacks.clone()));
        let inline_mini = cx.new(|_| InlineMiniEditor::new(mini_preferences, inline_callbacks));
        let live_bar =
            cx.new(|_| bar_editor::BarEditor::new(runtime.clone(), event_queue.clone(), false));
        let draft_bar =
            cx.new(|_| bar_editor::BarEditor::new(runtime.clone(), event_queue.clone(), true));
        draft_bar.update(cx, |v, _| v.attach_mini(appearance_mini.clone()));
        let bar_preview = draft_bar.read(cx).value.clone();
        let q = event_queue.clone();
        let provider_library = cx.new(|_| {
            crate::provider_library::Library::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::ProviderLibrary(s))),
            )
        });
        let q = event_queue.clone();
        let provider_accounts = cx.new(|_| {
            crate::provider_accounts::Accounts::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::ProviderAccounts(s))),
            )
        });
        let q = event_queue.clone();
        let discovery_pages = cx.new(|cx| {
            crate::discovery_pages::Pages::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::DiscoveryPage(s))),
                cx,
            )
        });
        let q = event_queue.clone();
        let cloud_library = cx.new(|_| {
            crate::cloud_library::CloudLibrary::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::CloudLibrary(s))),
            )
        });
        let q = event_queue.clone();
        let artist_profile = cx.new(|_| {
            crate::artist_profile_controller::Profile::new(
                runtime.clone(),
                Arc::new(move |s| push_event(&q, AppEvent::ArtistProfile(s))),
            )
        });
        if !is_tour_mode && runtime.is_some() {
            local_pages.update(cx, |p, _| {
                p.artist_profile_panel = Some(artist_profile.clone().into())
            });
            artist_profile.update(cx, |p, _| p.attach_pages(local_pages.downgrade()));
        }
        let q = event_queue.clone();
        let import_signal: Arc<dyn Fn(crate::external_import::Signal) + Send + Sync> =
            Arc::new(move |v| push_event(&q, AppEvent::ExternalImport(v)));
        let external_import = cx
            .new(|_| crate::external_import::Importer::new(runtime.clone(), import_signal.clone()));
        if !is_tour_mode && runtime.is_some() {
            external_import.update(cx, |v, cx| v.start_background(cx));
        }
        let service = external_import.read(cx).service();
        let external_detail =
            cx.new(|_| crate::external_import::Detail::new(service, import_signal));
        if !is_tour_mode {
            dialogs_host.update(cx, |h, _| {
                h.external_import = Some(external_import.clone().into())
            });
        }
        let settings_audio_panels = (!is_tour_mode && runtime.is_some()).then(|| {
            let q = event_queue.clone();
            let changed: Arc<dyn Fn() + Send + Sync> =
                Arc::new(move || push_event(&q, AppEvent::ProfileRouteChanged));
            [
                cx.new(|_| {
                    crate::hifi_profiles::OutputExtras::presets(runtime.clone(), changed.clone())
                }),
                cx.new(|_| crate::hifi_profiles::OutputExtras::managed(runtime.clone(), changed)),
            ]
        });
        let shared = Arc::new(Mutex::new(RenderSharedState {
            command_page: None,
            history_motion: (0, false),
            settings_audio_panels,
            imported_id: None,
            external_detail: (!is_tour_mode).then(|| external_detail.clone()),
            provider_library: (!is_tour_mode).then(|| provider_library.clone()),
            search_playlist_editor: None,
            provider_accounts: (!is_tour_mode).then(|| provider_accounts.clone()),
            cloud_library: (!is_tour_mode).then(|| cloud_library.clone()),
            discovery_pages: (!is_tour_mode).then(|| discovery_pages.clone()),
            accounts_open: false,
            inline_mini,
            live_bar,
            draft_bar,
            bar_preview,
            appearance_mini,
            event_queue: event_queue.clone(),
            active_page_id: "local-home".into(),
            active_tool: None,
            playing_page_open: false,
            local_pages_entity: local_pages.clone(),
            playing_music_entity: playing_music.clone(),
            streaming: bundle.streaming.clone(),
            login: bundle.login.clone(),
            radio_podcast: bundle.radio_podcast.clone(),
            network_sources: bundle.network_sources.clone(),
            zones: bundle.zones.clone(),
            plugins: bundle.plugins.clone(),
            rhine_archive: bundle.rhine_archive.clone(),
            dsp_workspace: bundle.dsp_workspace.clone(),
            appearance_workspace: bundle.appearance_workspace.clone(),
            settings_workspace: bundle.settings_workspace.clone(),
            nova_studio: None,
            appearance_classic: false,
        }));
        Self {
            local_pages,
            artist_profile,
            provider_library,
            provider_accounts,
            discovery_pages,
            cloud_library,
            external_detail,
            external_import,
            playing_music,
            dialogs_host,
            shared,
        }
    }

    fn attach_nova_studio(
        &self,
        runtime: &Option<Arc<TwilightRuntime>>,
        event_queue: &SharedEventQueue,
        cx: &mut Context<TwilightDesktopApp>,
    ) {
        let studio_bar =
            cx.new(|_| bar_editor::BarEditor::new(runtime.clone(), event_queue.clone(), false));
        let weak_shared = Arc::downgrade(&self.shared);
        let classic_rt = runtime.clone();
        let theme_events = event_queue.clone();
        let open_classic = std::rc::Rc::new(move |import: bool, cx: &mut App| {
            if let Some(shared) = weak_shared.upgrade()
                && let Ok(mut g) = shared.lock()
            {
                g.appearance_classic = true;
                // The Nova editor saves the background and now-playing stage straight to
                // settings; an untouched classic draft picks them up so saving there later
                // does not put the old ones back.
                if !g.appearance_workspace.dirty
                    && let Some(rt) = classic_rt.as_ref()
                {
                    let s = rt.app().settings().snapshot();
                    let m = &mut g.appearance_workspace;
                    m.draft.app_background = s.app_background.clone();
                    m.now_playing_background = match s.now_playing_background {
                        twilight_core::NowPlayingBackground::Fluid => "fluid",
                        twilight_core::NowPlayingBackground::Blur => "blur",
                        twilight_core::NowPlayingBackground::Solid => "solid",
                    }
                    .to_string();
                    m.now_playing_fluid_speed = s.now_playing_fluid.speed;
                    m.now_playing_audio_reactive = s.now_playing_fluid.audio_reactive;
                }
            }
            if import {
                push_event(&theme_events, AppEvent::AppearanceDomainEvent(appearance_controller::Event::ImportTheme));
            }
            cx.refresh_windows();
        });
        let studio = cx.new(|_| {
            crate::nova_studio::NovaStudio::new(
                runtime.clone(),
                studio_bar,
                bar_editor::BarEditor::begin,
                open_classic,
            )
        });
        cx.subscribe(&studio, |app, _, _: &crate::nova_studio::BackgroundChanged, cx| {
            app.sync_studio_wallpaper(cx);
        }).detach();
        if let Ok(mut g) = self.shared.lock() {
            g.nova_studio = Some(studio);
        }
        let weak_shared = Arc::downgrade(&self.shared);
        cx.set_global(twilight_ui::nova::OpenNovaStudio(std::rc::Rc::new(
            move |cx| {
                if let Some(shared) = weak_shared.upgrade()
                    && let Ok(mut g) = shared.lock()
                {
                    g.appearance_classic = false;
                }
                cx.refresh_windows();
            },
        )));
    }

    fn create_shell(
        &self,
        bundle: &SeededStateBundle,
        context: Option<&SessionContext>,
        event_queue: &SharedEventQueue,
        locale: twilight_core::AppLocale,
        cx: &mut Context<TwilightDesktopApp>,
    ) -> AppShellView {
        let runtime = context.and_then(|ctx| ctx.runtime.as_ref());
        let runtime_info = CoreRuntimeInfo::default();
        let mut shell_model = ShellViewModel::default();
        shell_model.window.width = MAIN_WINDOW_WIDTH_PX;
        shell_model.window.height = MAIN_WINDOW_HEIGHT_PX;
        shell_model.window.scroll_behind_caption = false;
        shell_model.liquid_glass_chrome =
            cx.global::<ActiveThemeState>().liquid_glass.playbar_enabled;
        shell_model.menu_open = false;
        shell_model.active_page_id = "local-home".into();
        shell_model.locale = locale;
        shell_model.pages = crate::navigation_projection::project_catalog(
            &runtime
                .map(|runtime| runtime.app().settings().snapshot().navigation_pages)
                .unwrap_or_default(),
            &Default::default(),
            locale,
        );
        shell_model.active_route_title = page_title_for_id("local-home", &shell_model).into();
        shell_model.expanded_groups = Vec::new();
        for page in shell_model.pages.iter().filter(|page| {
            page.visible && matches!(page.id.as_str(), "analytics" | "radio" | "network")
        }) {
            if let Some(group) = &page.group_id
                && !shell_model.expanded_groups.contains(group)
            {
                shell_model.expanded_groups.push(group.clone());
            }
        }
        shell_model.playback = bundle.shell_playback.clone();
        shell_model.queue = bundle.shell_queue.clone();
        shell_model.hifi = bundle.shell_hifi.clone();

        let q_shell = event_queue.clone();
        let mut shell_view = AppShellView::with_model(
            &runtime_info,
            shell_model,
            ShellActions::with_handler(move |a| {
                push_event(&q_shell, AppEvent::Shell(a.clone()));
            }),
        );

        let shared_render = self.shared.clone();
        shell_view.set_content_renderer(Arc::new(move |shell_m, geom| {
            render_routed_page_content(&shared_render, shell_m, geom)
        }));
        if let Some(ctx) = context {
            let debug_host = ctx.debug_session.clone();
            let q_notice = event_queue.clone();
            shell_view.set_debug_session_notice_builder(Some(Arc::new(
                move |show_player_bar, window, cx| {
                    crate::debug_session_controller::build_debug_session_notice_element(
                        &debug_host,
                        &q_notice,
                        show_player_bar,
                        window,
                        cx,
                    )
                },
            )));
        }
        shell_view
    }
}

#[cfg(windows)]
fn resolve_production_dirs() -> (PathBuf, PathBuf) {
    let local_app = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("TwilightEchoGPUI");
    (local_app.join("data"), local_app.join("cache"))
}

pub(crate) fn resolve_production_paths() -> anyhow::Result<AppCorePaths> {
    if let Some(root) = std::env::var_os("TWILIGHT_GPUI_PROFILE") {
        let paths = AppCorePaths::isolated(PathBuf::from(root));
        return Ok(if let Some(legacy) = std::env::var_os("TWILIGHT_GPUI_TEST_LEGACY_PROFILE") {
            paths.with_legacy_userdata_dir(PathBuf::from(legacy))
        } else {
            paths
        });
    }
    #[cfg(windows)]
    let (data, cache) = resolve_production_dirs();
    #[cfg(unix)]
    let (data, cache) = crate::unix_profile::directories()?;
    Ok(AppCorePaths::from_dirs(data, cache))
}
