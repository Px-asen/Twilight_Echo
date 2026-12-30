use super::*;

impl Render for TwilightDesktopApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A removed control (or an explicit blur) leaves no dispatch path to the
        // application's keyboard handler. Restore the body only after the new
        // frame has registered its controls, preserving newly assigned focus.
        let keyboard_root = self.focus_handle.clone();
        window.defer(cx, move |window, cx| {
            if window
                .focused(cx)
                .is_none_or(|focus| !focus.is_rendered(window))
            {
                window.focus(&keyboard_root, cx);
            }
        });
        self.sync_appearance_window_theme(window, cx);
        self.reconcile_sidebar_widget_flyout(window, cx);
        let playback_shell = self.shell.read(cx);
        let playback_overlay = twilight_ui::playback_surface_motion::begin(
            playback_shell.model.window.immersive,
            playback_shell.model.bar_motion_ms,
            !self.rhine.active
                && playback_shell.model.active_tool != Some(TitleBarTool::Appearance),
            window,
            cx,
        );
        let html_page = matches!(
            plugins_controller::PLUGIN_OVERLAY_STORE
                .read()
                .active_experience,
            Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge { .. })
        );
        let host_panel = (self.rhine.active || self.sdk_collection.is_some() || html_page)
            && self.shared.lock().is_ok_and(|s| s.active_tool.is_some());
        if self.sdk_focus_pending
            && let Some(v) = &self.sdk_collection
        {
            self.sdk_return_focus = window.focused(cx);
            v.read(cx).focus.clone().focus(window, cx);
            self.sdk_focus_pending = false;
        }
        let console_tone = host_panel.then(|| {
            self.sdk_collection
                .as_ref()
                .is_some_and(|v| v.read(cx).night())
                || self.rhine.view.as_ref().is_some_and(|v| {
                    v.read(cx).preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night
                })
        });
        ActiveThemeState::set_console_theme(window.window_handle().window_id(), console_tone, cx);
        if self.rhine.host_panel != host_panel {
            use gpui::Focusable;
            self.rhine.host_panel = host_panel;
            if host_panel {
                let focus = self
                    .rhine
                    .console_focus
                    .get_or_insert_with(|| cx.focus_handle());
                window.focus(focus, cx);
            } else if let Some(v) = &self.sdk_collection {
                v.read(cx).focus.clone().focus(window, cx);
            } else if self.rhine.active
                && let Some(view) = &self.rhine.view
            {
                window.focus(&view.read(cx).focus_handle(cx), cx);
            }
        }
        if self.rhine.focus_pending
            && let Some(view) = &self.rhine.view
        {
            use gpui::Focusable;
            self.rhine.return_focus = window.focused(cx);
            window.focus(&view.read(cx).focus_handle(cx), cx);
            self.rhine.focus_pending = false;
        } else if self.rhine.restore_focus {
            window.focus(
                self.rhine
                    .return_focus
                    .as_ref()
                    .unwrap_or(&self.focus_handle),
                cx,
            );
            self.rhine.restore_focus = false;
        }
        // Full-window appearance preview renders the underlying page while the
        // editor session remains open. Its responsive geometry follows that page.
        let page_visible = self.shared.lock().is_ok_and(|s| {
            !s.accounts_open
                && !s.playing_page_open
                && (s.active_tool.is_none()
                    || (s.active_tool == Some(TitleBarTool::Appearance)
                        && !s.nova_studio_shown()
                        && s.appearance_workspace.full_window_preview))
        });
        let home = page_visible
            && self
                .shared
                .lock()
                .is_ok_and(|s| matches!(s.active_page_id.as_str(), "home" | "local-home"));
        if home {
            let local = &self.local_pages.read(cx).model;
            let variant = twilight_pages::local_pages::resolve_home_variant(
                local.home_page_mode,
                local.total_library_tracks,
                local.preset_id,
            );
            let shell = self.shell.read(cx);
            let custom = shell.model.custom_layout.is_some();
            let width = window.viewport_size().width.as_f32();
            let geom = shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window, cx));
            let content_width = if geom.custom_grid.is_some() {
                geom.content_rect.width
            } else {
                width
                    - 8.0
                    - if width > 900.0 && geom.primary_navigation_rect.is_some() {
                        geom.side_menu.bounds.width
                    } else {
                        0.0
                    }
            };
            let sound_field = variant == twilight_pages::local_pages::HomeVariant::SoundFieldHome;
            let has_bar = if sound_field {
                content_width - 10. <= 820.
            } else {
                shell.model.window.has_player_bar
            };
            let bar = geom.player_bar.presentation;
            let wire = |r: twilight_shell::metrics::ShellRect| [r.x, r.y, r.width, r.height];
            let bar_rect =
                if !has_bar || bar.hidden || (bar.auto_hide && !shell.model.auto_hide_revealed) {
                    None
                } else {
                    geom.custom_grid
                        .as_ref()
                        .map(|g| g.player_bar)
                        .unwrap_or(Some(geom.player_bar.bounds))
                        .map(wire)
                };
            let title = Some(wire(
                geom.custom_grid
                    .as_ref()
                    .map(|g| g.title_bar)
                    .unwrap_or(geom.title_bar.bounds),
            ));
            let chrome = twilight_pages::local_pages::HomeChrome {
                bar: bar_rect,
                title,
                motion: shell.model.bar_motion_ms > 120,
            };
            self.local_pages.update(cx, |p, _| {
                p.home_host_width = Some(content_width);
                p.home_chrome = chrome;
                p.home_bar_yields_transport = bar.hidden || bar.auto_hide;
            });
            self.shell.update(cx, |s, _| {
                if sound_field {
                    s.model.window.has_player_bar = has_bar;
                }
                s.model.window.scroll_behind_caption =
                    variant == twilight_pages::local_pages::HomeVariant::LocalHome && !custom;
            });
        } else {
            let library_page = page_visible
                && self.shared.lock().is_ok_and(|s| {
                    matches!(
                        s.active_page_id.as_str(),
                        "allSongs" | "folders" | "albums" | "artists"
                    )
                });
            let local = &self.local_pages.read(cx).model;
            // SongList owns its 68px caption clearance for collection grids as
            // well as tables. Adding the shell's 44px inset moves both the
            // header and every virtual row away from their original position.
            let library_scroll = library_page
                && matches!(
                    local.detail_section,
                    twilight_pages::local_pages::LibraryDetailSection::Tracks
                        | twilight_pages::local_pages::LibraryDetailSection::AlbumDetail
                );
            if page_visible
                && matches!(
                    local.detail_section,
                    twilight_pages::local_pages::LibraryDetailSection::Tracks
                        | twilight_pages::local_pages::LibraryDetailSection::AlbumDetail
                        | twilight_pages::local_pages::LibraryDetailSection::ArtistDetail
                        | twilight_pages::local_pages::LibraryDetailSection::ArtistIdentity
                )
            {
                let shell = self.shell.read(cx);
                let geom =
                    shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window, cx));
                let bar = geom.player_bar.presentation;
                let wire = |r: twilight_shell::metrics::ShellRect| [r.x, r.y, r.width, r.height];
                let chrome = twilight_pages::local_pages::HomeChrome {
                    bar: (shell.model.window.has_player_bar
                        && !bar.hidden
                        && (!bar.auto_hide || shell.model.auto_hide_revealed))
                        .then(|| {
                            geom.custom_grid
                                .as_ref()
                                .map_or(Some(geom.player_bar.bounds), |grid| grid.player_bar)
                        })
                        .flatten()
                        .map(wire),
                    title: Some(wire(
                        geom.custom_grid
                            .as_ref()
                            .map_or(geom.title_bar.bounds, |g| g.title_bar),
                    )),
                    motion: shell.model.bar_motion_ms > 120,
                };
                let policy = shell.model.bar_motion_ms;
                self.local_pages.update(cx, |p, _| {
                    p.home_chrome = chrome;
                    p.catalog_motion_ms = policy;
                });
            }
            let local = &self.local_pages.read(cx).model;
            let genre_mosaic = page_visible
                && self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.active_page_id == "genres")
                && local.active_genre.is_none()
                && matches!(
                    local.detail_section,
                    twilight_pages::local_pages::LibraryDetailSection::GenreBrowse
                        | twilight_pages::local_pages::LibraryDetailSection::GenreWorkspace
                );
            let network_scroll = page_visible
                && self
                    .shared
                    .lock()
                    .is_ok_and(|s| matches!(s.active_page_id.as_str(), "network" | "zones"));
            let behind = (library_scroll || genre_mosaic || network_scroll)
                && self.shell.read(cx).model.custom_layout.is_none();
            if self.shell.read(cx).model.window.scroll_behind_caption != behind {
                self.shell
                    .update(cx, |s, _| s.model.window.scroll_behind_caption = behind);
            }
        }
        if home {
            let m = &self.local_pages.read(cx).model;
            if twilight_pages::local_pages::resolve_home_variant(
                m.home_page_mode,
                m.total_library_tracks,
                m.preset_id,
            ) == twilight_pages::local_pages::HomeVariant::LocalHome
            {
                self.mount_home_signal(cx);
            }
        }
        self.attach_genre_workspaces(cx);
        self.attach_genre_browser(cx);
        self.attach_music_focus(cx);
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                audit.elements.clear()
            });
        }
        let dh_m = &self.dialogs_host.read(cx).model;
        let show_dialogs = self.dialogs_host.read(cx).motion.mounted()
            || self.dialogs_host.read(cx).center_motion.mounted()
            || dh_m.metadata_consent.visible
            || self.dialogs_host.read(cx).command_palette_mounted()
            || dh_m.active_dialog.is_some()
            || dh_m.file_tags.is_some()
            || dh_m.task_center_open
            || dh_m.experience_flyout_open;
        let page_dialog = dh_m.active_dialog == Some(DialogKind::PlaylistAction)
            && dh_m.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary
            && !dh_m.task_center_open
            && !dh_m.experience_flyout_open
            && !dh_m.metadata_consent.visible;
        let signal_open = self
            .home_signal
            .panel
            .as_ref()
            .is_some_and(|p| p.read(cx).open);
        if !home
            && signal_open
            && let Some(panel) = self.home_signal.panel.as_ref()
        {
            panel.update(cx, |p, _| p.open = false);
        }
        let overlay = page_dialog
            .then(|| self.dialogs_host.clone().into())
            .or_else(|| {
                (home && signal_open)
                    .then(|| self.home_signal.layer.clone().map(Into::into))
                    .flatten()
            });
        self.shell.update(cx, |shell, _| {
            shell.page_overlay = overlay;
            shell.drawer_modal_open = show_dialogs;
        });

        let mut root = div()
            .id("twilight-desktop-app")
            .on_mouse_move(cx.listener(|s, e: &gpui::MouseMoveEvent, w, cx| {
                if !s.shell.read(cx).model.window.mv_cinema_active {
                    return;
                }
                let y = e.position.y.as_f32();
                let h = w.viewport_size().height.as_f32();
                let before = s.shell.read(cx).model.window.mv_cinema_revealed;
                let shown = s.cinema.tick(
                    true,
                    Some((e.position.x.as_f32(), y)),
                    h,
                    s.playing_music.read(cx).holds_movie_chrome(),
                    Instant::now(),
                );
                // Use the motion event's point: a complete crossing can occur between two audio ticks.
                if shown != before {
                    s.shell.update(cx, |sh, cx| {
                        sh.model.window.mv_cinema_revealed = shown;
                        cx.notify()
                    });
                    s.playing_music.update(cx, |p, cx| {
                        p.model.mv_chrome_revealed = shown;
                        cx.notify()
                    });
                    cx.notify();
                }
            }))
            .track_focus(&self.focus_handle)
            // Dialogs are siblings of the shell, so they must inherit the same bundled faces.
            .font(gpui::Font {
                family: cx.global::<ActiveThemeState>().palette.font_family.clone(),
                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..Default::default()
            })
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_up(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    this.handle_browser_history(false, std::time::Instant::now(), window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| {
                    this.handle_browser_history(true, std::time::Instant::now(), window, cx);
                    cx.stop_propagation();
                }),
            )
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.keyboard_focus = false))
            .capture_key_down(cx.listener(Self::handle_window_shortcut))
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                self.sdk_collection
                    .as_ref()
                    .map(|v| v.clone().into_any_element())
                    .or_else(|| {
                        self.rhine
                            .view
                            .as_ref()
                            .filter(|_| self.rhine.active)
                            .map(|v| v.clone().into_any_element())
                    })
                    .unwrap_or_else(|| self.shell.clone().into_any_element()),
            );

        if let Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge {
            plugin_id,
            experience_id,
            title,
            ..
        }) = plugins_controller::PLUGIN_OVERLAY_STORE
            .read()
            .active_experience
            .clone()
        {
            let events = self.event_queue.clone();
            let page=div().absolute().inset_0().top(px(40.)).bg(cx.global::<ActiveThemeState>().palette.app_bg).flex().flex_col()
                .child(div().h(px(36.)).flex_shrink_0().px_3().flex().items_center().gap_3()
                    .child(twilight_ui::BohrButton::new("html-page-back","返回 Twilight Echo").size(twilight_ui::BohrButtonSize::Sm).on_click(move|_,_,_|push_event(&events,AppEvent::Plugin(twilight_shell::hub_pages::PluginAction::ClosePluginExperience))))
                    .child(title.clone()))
                .child(div().flex_1().min_h_0().child(twilight_shell::html_experience::HtmlExperience::new(plugin_id,experience_id,title,twilight_shell::html_experience::Placement::Page)));
            root = root.child(page);
        }
        if host_panel {
            root = root.child(self.render_rhine_console(window, cx));
        }
        if let Some(v) = &self.sdk_collection {
            let events = self.event_queue.clone();
            let tone = if v.read(cx).night() {
                twilight_gpu_fx::rhine::ArchiveTone::Night
            } else {
                twilight_gpu_fx::rhine::ArchiveTone::Day
            };
            root = root.child(rhine_window::render(
                tone,
                Arc::new(move |command| push_event(&events, AppEvent::RhineWindow(command))),
            ));
        } else if self.rhine.active
            && let Some(view) = &self.rhine.view
        {
            let events = self.event_queue.clone();
            root = root.child(rhine_window::render(
                view.read(cx).preferences.theme,
                Arc::new(move |command| {
                    push_event(&events, AppEvent::RhineWindow(command));
                }),
            ));
        }

        if let Some(editor) = &self.lyric_editor {
            root = root.child(editor.clone());
        }
        // Browser-native dialogs retain their top layer (including the scrim) on
        // exit. Ordinary notices remain above DOM overlays, but below a native modal.
        let notices_below_modal = self.dialogs_host.read(cx).native_dialog_above_notices();
        if notices_below_modal {
            root = root.child(self.render_shell_overlay_host(cx));
        }
        if (show_dialogs || self.dialogs_host.read(cx).flyout_motion.mounted()) && !page_dialog {
            root = root.child(div().absolute().inset_0().child(self.dialogs_host.clone()));
        }

        if let Some(overlay) = self.backup_overlay(window, cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.settings_file_overlay(window, cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.removal_overlay(window, cx) {
            root = root.child(overlay);
        }
        if !notices_below_modal {
            root = root.child(self.render_shell_overlay_host(cx));
        }
        root = root.child(playback_overlay.painter());
        if let Some(tools) = self.playlist_tools.clone() {
            root = root.child(div().absolute().inset_0().child(tools));
        }
        if let Some(picker) = self.playlist_picker.clone() {
            root = root.child(div().absolute().inset_0().child(picker));
        }
        if let Some(welcome) = self.welcome_overlay() {
            root = root.child(welcome);
        }

        let _ = &self.tour_covers;
        root
    }
}

/// Constructs `WindowOptions` matching Electron's frameless Acrylic `1495x883` shell.
pub fn main_window_options(cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(
        None,
        size(px(MAIN_WINDOW_WIDTH_PX), px(MAIN_WINDOW_HEIGHT_PX)),
        cx,
    );
    let window_transparency = cx
        .try_global::<crate::desktop_session::SessionContext>()
        .and_then(|ctx| ctx.runtime.as_ref())
        .map(|rt| rt.app().settings().snapshot().window_transparency)
        .unwrap_or(true);
    let window_background = if window_transparency {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(twilight_ui::PRODUCT_NAME.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_owns_titlebar_drag: true,
        #[cfg(target_os = "linux")]
        app_id: Some("twilight-echo".into()),
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        is_resizable: true,
        is_minimizable: true,
        window_background,
        window_min_size: Some(cx.primary_display().map_or(size(px(760.), px(692.)), |d| {
            saved_main_window::minimum(d.visible_bounds().size)
        })),
        ..Default::default()
    }
}

pub(super) fn render_routed_page_content(
    shared: &Arc<Mutex<RenderSharedState>>,
    shell_model: &ShellViewModel,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let live = shared
        .lock()
        .ok()
        .filter(|s| {
            s.active_tool == Some(TitleBarTool::Appearance)
                && !s.nova_studio_shown()
                && s.appearance_workspace.full_window_preview
        })
        .map(|s| s.event_queue.clone());
    let page = render_routed_page_inner(shared, shell_model, geom, live.is_some());
    let page = route_motion::wrap(shared, shell_model, page);
    let page = twilight_ui::playback_surface_motion::route(page);
    if let Some(events) = live {
        return div()
            .relative()
            .size_full()
            .child(page)
            .child(appearance_controller::full_preview_toolbar(events))
            .into_any_element();
    }
    page
}
fn render_routed_page_inner(
    shared: &Arc<Mutex<RenderSharedState>>,
    shell_model: &ShellViewModel,
    geom: &ResolvedShellGeometry,
    appearance_live: bool,
) -> AnyElement {
    let Ok(snap) = shared.lock() else {
        return div().into_any_element();
    };
    let eq = snap.event_queue.clone();

    if snap.accounts_open
        && let Some(v) = &snap.provider_accounts
    {
        return div()
            .size_full()
            .min_h_0()
            .child(v.clone())
            .into_any_element();
    }
    if snap.playing_page_open {
        let pm = snap.playing_music_entity.clone();
        return div().size_full().child(pm).into_any_element();
    }
    if snap.nova_studio_shown()
        && let Some(v) = &snap.nova_studio
    {
        return div()
            .size_full()
            .min_h_0()
            .pb(px(geom.player_bar.bottom_clearance_px))
            .child(v.clone())
            .into_any_element();
    }

    if let Some(tool) = snap
        .active_tool
        .filter(|t| !appearance_live || *t != TitleBarTool::Appearance)
    {
        let el: AnyElement = match tool {
            TitleBarTool::Dsp => {
                dsp_workspace_controller::render_dsp_workspace(&snap.dsp_workspace, eq)
            }
            TitleBarTool::Appearance => div()
                .size_full()
                .min_h_0()
                .pb(px(geom.player_bar.bottom_clearance_px))
                .child(appearance_controller::render_appearance_workspace(
                    &snap.appearance_workspace,
                    eq,
                    snap.draft_bar.clone().into(),
                    &snap.bar_preview,
                    shell_model,
                    geom.player_bar.bottom_clearance_px,
                ))
                .into_any_element(),
            TitleBarTool::Settings => {
                let width = if geom.custom_grid.is_none() {
                    shell_model.window.width - geom.frame.content_left_padding
                } else {
                    geom.content_rect.width
                };
                settings_controller::render_settings_workspace(
                    &snap.settings_workspace,
                    eq,
                    width,
                    snap.inline_mini.clone().into(),
                    snap.live_bar.clone(),
                    snap.settings_audio_panels
                        .clone()
                        .map(|views| views.map(Into::into)),
                )
            }
            TitleBarTool::Zones => network_controller::render_zones_view(&snap.zones, eq, geom),
            TitleBarTool::Plugins => {
                plugins_controller::render_plugins_view(&snap.plugins, eq, geom)
            }
        };
        return el;
    }

    if snap.imported_id.is_some()
        && let Some(v) = &snap.external_detail
    {
        return div()
            .size_full()
            .min_h_0()
            .child(v.clone())
            .into_any_element();
    }
    if matches!(snap.active_page_id.as_str(), "streaming-home" | "discover")
        && let Some(v) = &snap.discovery_pages
    {
        return div()
            .size_full()
            .min_h_0()
            .child(v.clone())
            .into_any_element();
    }
    if snap.active_page_id == "cloud"
        && let Some(v) = &snap.cloud_library
    {
        return div()
            .size_full()
            .min_h_0()
            .child(v.clone())
            .into_any_element();
    }
    if matches!(snap.active_page_id.as_str(), "library" | "recent")
        && let Some(v) = &snap.provider_library
    {
        return div()
            .size_full()
            .min_h_0()
            .when(snap.active_page_id == "recent", |d| {
                d.pb(px(geom.player_bar.bottom_clearance_px))
            })
            .child(v.clone())
            .into_any_element();
    }
    if let Some((id, p)) = &snap.command_page
        && id == &snap.active_page_id
    {
        return p.clone().into_any_element();
    }
    match snap.active_page_id.as_str() {
        "streaming-home" | "discover" | "library" | "cloud" | "search" => {
            let page = search_controller::render_streaming_view(&snap.streaming, eq, geom);
            if snap.active_page_id == "search"
                && let Some(editor) = &snap.search_playlist_editor
            {
                div()
                    .relative()
                    .size_full()
                    .child(page)
                    .child(editor.clone())
                    .into_any_element()
            } else {
                page
            }
        }
        "login" => search_controller::render_login_view(&snap.login, eq, geom),
        "radio" => network_controller::render_radio_view(&snap.radio_podcast, eq, geom),
        "network" => network_controller::render_network_view(&snap.network_sources, eq, geom),
        "zones" => network_controller::render_zones_view(&snap.zones, eq, geom),
        "plugins" => plugins_controller::render_plugins_view(&snap.plugins, eq, geom),
        "rhine-archive" => plugins_controller::render_rhine_view(&snap.rhine_archive, eq, geom),
        _ => div()
            .size_full()
            .child(snap.local_pages_entity.clone())
            .into_any_element(),
    }
}

pub(crate) fn wrap_hub_scrollable(el: AnyElement, geom: &ResolvedShellGeometry) -> AnyElement {
    div()
        .id("hub-scroll-pane")
        .size_full()
        .overflow_y_scroll()
        .px(px(24.0))
        .pt(px(16.0))
        .pb(px(geom.player_bar.bottom_clearance_px.max(96.0)))
        .child(el)
        .into_any_element()
}
