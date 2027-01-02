use super::*;

impl TwilightDesktopApp {
    // The Studio is a foreground tool. Refresh only the live wallpaper while
    // dragging; rebuilding playback and navigation for every tick is expensive.
    pub(super) fn sync_studio_wallpaper(&mut self, cx: &mut Context<Self>) {
        let page = if self.shell.read(cx).model.active_page_id.starts_with("streaming")
            || self.shell.read(cx).model.active_page_id == "login" {
            twilight_theme::AppBackgroundPage::Streaming
        } else {
            twilight_theme::AppBackgroundPage::Local
        };
        let theme = cx.global::<ActiveThemeState>();
        let b = theme.resolved_page_background(Some(page));
        let picture = b.has_image.then(|| {
            theme.native_asset_url(&b.background.image).or_else(|| {
                background_assets::pref_path(self.runtime.as_ref()?, &b.background.image)
                    .map(|p| p.to_string_lossy().into_owned())
            })
        }).flatten();
        let color = b.color_override.then(|| if theme.tone == ThemeTone::Dark {
            b.background.dark
        } else {
            b.background.light
        });
        let bitmap = self.decode_cached_wallpaper(picture.as_deref());
        self.shell.update(cx, |sh, cx| {
            sh.background_image = picture;
            sh.background_bitmap = bitmap;
            sh.background_color = color;
            sh.background_effect = b.effect;
            cx.notify();
        });
    }

    pub(crate) fn sync_shell_chrome(&mut self, cx: &mut Context<Self>) {
        let locale = self
            .runtime
            .as_ref()
            .map(|r| r.app().resolved_locale())
            .unwrap_or_default();
        if self.shell.read(cx).model.locale != locale {
            crate::localization::apply_locale(locale, cx);
            let prefs = self
                .runtime
                .as_ref()
                .map(|rt| rt.app().settings().snapshot().navigation_pages)
                .unwrap_or_default();
            let pages = crate::navigation_projection::project_catalog(
                &prefs,
                &self.dialogs_host.read(cx).model.navigation_editor.catalog,
                locale,
            );
            self.shell.update(cx, |sh, cx| {
                sh.model.locale = locale;
                sh.model.pages = pages;
                sh.model.active_route_title =
                    page_title_for_id(&sh.model.active_page_id, &sh.model).into();
                cx.notify();
            });
            self.dialogs_host.update(cx, |host, cx| {
                host.palette_context.translator = Some(twilight_core::Translator::new(locale));
                host.palette_pages = build_palette_pages_for(locale);
                cx.notify();
            });
            self.sync_account_badge(cx);
            self.refresh_palette(cx);
        }
        self.sync_search_playlist_capability(cx);
        let (
            active_page_id,
            active_tool,
            playing_open,
            imported_detail,
            network_browse,
            center_pills,
        ) = self
            .shared
            .lock()
            .map(|g| {
                (
                    if g.accounts_open {
                        "login".into()
                    } else {
                        g.active_page_id.clone()
                    },
                    if g.accounts_open { None } else { g.active_tool },
                    !g.accounts_open && g.playing_page_open,
                    g.imported_id.is_some(),
                    g.network_sources.browsing_profile_id.is_some(),
                    if !g.accounts_open
                        && g.active_tool == Some(TitleBarTool::Appearance)
                        && !g.nova_studio_shown()
                    {
                        appearance_controller::page_dock(&g.appearance_workspace, locale)
                    } else {
                        vec![]
                    },
                )
            })
            .unwrap_or((String::new(), None, false, false, false, Vec::new()));

        let is_login = active_page_id == "login" && active_tool.is_none();
        let nova_studio_shown = self.shared.lock().is_ok_and(|g| g.nova_studio_shown());
        let appearance_live_window = active_tool == Some(TitleBarTool::Appearance)
            && !nova_studio_shown
            && self
                .shared
                .lock()
                .is_ok_and(|g| g.appearance_workspace.full_window_preview);
        let hide_player_bar = (playing_open && self.playing_music.read(cx).model.visualizer_open)
            || is_login
            || !appearance_live_window
                && !nova_studio_shown
                && matches!(
                    active_tool,
                    Some(
                        TitleBarTool::Dsp
                            | TitleBarTool::Appearance
                            | TitleBarTool::Settings
                            | TitleBarTool::Plugins
                    )
                );

        let bar_mode = match twilight_theme::resolve_theme_player_bar_mode(
            Some(&cx.global::<ActiveThemeState>().selection),
            cx.global::<ActiveThemeState>().user_profile.as_ref(),
        ) {
            Some(twilight_theme::PlayerBarMode::Compact) => PlayerBarMode::Compact,
            Some(twilight_theme::PlayerBarMode::Mini) => PlayerBarMode::Mini,
            Some(twilight_theme::PlayerBarMode::Standard) => PlayerBarMode::Standard,
            None => match self.preset_id {
                BuiltInThemePresetId::AuroraReference | BuiltInThemePresetId::ObsidianGlass => {
                    PlayerBarMode::Compact
                }
                _ => PlayerBarMode::Standard,
            },
        };

        let search_back = if active_page_id == "search" {
            self.shared
                .lock()
                .ok()
                .and_then(|s| crate::search_page::back_action(&s.streaming))
        } else {
            None
        };
        let provider_detail = (matches!(active_page_id.as_str(), "streaming-home" | "discover")
            && self.discovery_pages.read(cx).has_detail())
            || (active_page_id == "library" && self.provider_library.read(cx).has_detail());
        let local = &self.local_pages.read(cx).model;
        let genre_detail = active_page_id == "genres" && local.active_genre.is_some();
        let local_detail = match active_page_id.as_str() {
            "folders" => local.curation.active_folder.is_some(),
            "albums" | "artists" | "playlists" | "aggregate" | "allSongs"
                if local.route == LocalPageRoute::SongList =>
            {
                match local.detail_section {
                    LibraryDetailSection::AlbumDetail => local.selected_album.is_some(),
                    LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                        local.selected_artist.is_some()
                    }
                    LibraryDetailSection::PlaylistDetail => local.selected_playlist.is_some(),
                    _ => false,
                }
            }
            _ => false,
        };
        let secondary_page = !playing_open
            && (is_login
                || imported_detail
                || local_detail
                || provider_detail
                || genre_detail
                || (active_page_id == "network" && network_browse)
                || matches!(search_back, Some(StreamingAction::CloseDetail)));
        let can_back = search_back.is_some()
            || provider_detail
            || genre_detail
            || (active_page_id == "network" && self.network_back_action().is_some())
            || playing_open
            || is_login
            || active_tool.is_some()
            || !self.history_back.is_empty();
        // Like useAppNavigation, a foreground tool owns the current page until dismissed.
        let can_fwd =
            !is_login && !playing_open && active_tool.is_none() && !self.history_forward.is_empty();

        let settings = self.runtime.as_ref().map(|r| r.app().settings().snapshot());
        if let Some(s) = &settings {
            self.apply_frontend_edition(s.frontend_edition, cx);
        }
        let page = if playing_open {
            twilight_theme::AppBackgroundPage::Player
        } else if active_tool == Some(TitleBarTool::Settings) {
            twilight_theme::AppBackgroundPage::Settings
        } else if active_page_id.starts_with("streaming") || active_page_id == "login" {
            twilight_theme::AppBackgroundPage::Streaming
        } else {
            twilight_theme::AppBackgroundPage::Local
        };
        let theme_snapshot = cx.global::<ActiveThemeState>().clone();
        let dark = theme_snapshot.tone == ThemeTone::Dark;
        let backdrop = Some(theme_snapshot.resolved_page_background(Some(page)));
        let default_home_ambient_allowed = !backdrop.as_ref().is_some_and(|b| b.custom_background)
            && !settings.as_ref().is_some_and(|s| s.window_transparency);
        let effect = backdrop.as_ref().map(|b| b.effect).unwrap_or_default();
        let picture = backdrop.as_ref().filter(|b| b.has_image).and_then(|b| {
            theme_snapshot
                .native_asset_url(&b.background.image)
                .or_else(|| {
                    background_assets::pref_path(self.runtime.as_ref()?, &b.background.image)
                        .map(|p| p.to_string_lossy().into_owned())
                })
        });
        // As in the Electron player, album art does not choose the metadata ink.
        // Custom page backgrounds replace that artwork stage and own their foreground.
        // The source keys the MV scrim off the per-player data attribute,
        // not the light/dark application theme. Theme-owned artwork uses black.
        let mv_dark_text = backdrop.as_ref().is_some_and(|b| {
            playing_open
                && b.custom_background
                && match b.effect.text_tone {
                    twilight_theme::BackgroundTextTone::Dark => true,
                    twilight_theme::BackgroundTextTone::Light => false,
                    twilight_theme::BackgroundTextTone::Theme => {
                        twilight_theme::resolve_background_palette(
                            &b.background,
                            if dark {
                                twilight_theme::AppearanceLayerTone::Dark
                            } else {
                                twilight_theme::AppearanceLayerTone::Light
                            },
                        )
                        .is_some_and(|p| p.text_tone == twilight_theme::AppearanceLayerTone::Dark)
                    }
                }
        });
        let player_background_ink = backdrop
            .as_ref()
            .filter(|b| playing_open && b.custom_background)
            .map(|b| {
                let vars = twilight_theme::background_css_variables(
                    &b.background,
                    if dark {
                        twilight_theme::AppearanceLayerTone::Dark
                    } else {
                        twilight_theme::AppearanceLayerTone::Light
                    },
                );
                let color = |key: &str| {
                    twilight_ui::parse_css_color(&vars[key])
                        .expect("resolved background text is a color")
                };
                (color("--appearance-text"), color("--appearance-muted"))
            });
        let color = backdrop.filter(|b| b.color_override).map(|b| {
            if dark {
                b.background.dark
            } else {
                b.background.light
            }
        });
        let bitmap = self.decode_cached_wallpaper(picture.as_deref());
        let liquid_glass_chrome = theme_snapshot.liquid_glass.playbar_enabled;
        let bar = settings.as_ref().map(bar_preferences::EditorValue::read);
        let system_reduced = onboarding_controller::reduced_motion();
        cx.set_global(twilight_ui::native_style_scope::NativeMediaPreferences {
            reduced_motion: system_reduced,
        });
        let motion_ms = match settings
            .as_ref()
            .map(|s| s.motion_preference)
            .unwrap_or_default()
        {
            twilight_core::MotionPreference::Off => 0,
            twilight_core::MotionPreference::Reduced => 120,
            twilight_core::MotionPreference::System if system_reduced => 120,
            _ => 280,
        };
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.motion_tier = motion_ms;
        }
        if self.provider_accounts.read(cx).motion_tier != motion_ms {
            self.provider_accounts.update(cx, |a, cx| {
                a.motion_tier = motion_ms;
                cx.notify()
            });
        }
        let animate_names = motion_ms > 120;
        if cx
            .try_global::<twilight_ui::name_entry_motion::Policy>()
            .is_none_or(|p| p.0 != animate_names)
        {
            cx.set_global(twilight_ui::name_entry_motion::Policy(animate_names));
        }

        self.dialogs_host.update(cx, |h, _| {
            h.motion_tier = motion_ms;
            h.motion_focus_fallback = Some(self.focus_handle.clone());
        });
        let live_np_backdrop = match theme_snapshot.player_backdrop() {
            twilight_theme::ThemePlayerBackdrop::Fluid => {
                twilight_core::NowPlayingBackground::Fluid
            }
            twilight_theme::ThemePlayerBackdrop::Image
            | twilight_theme::ThemePlayerBackdrop::Solid => {
                twilight_core::NowPlayingBackground::Solid
            }
            _ => twilight_core::NowPlayingBackground::Blur,
        };
        let live_np_fluid = twilight_core::NowPlayingFluidSettings {
            speed: theme_snapshot.now_playing_fluid_speed.clamp(0.25, 2.5),
            audio_reactive: theme_snapshot.now_playing_audio_reactive,
        };
        if let Some(s) = settings.as_ref() {
            self.playing_music.update(cx, |page, _| {
                if self.lyric_editor.is_none() && !self.settings_domain.lyrics.dirty() {
                    page.set_lyric_appearance(
                        twilight_pages::playing_music::LyricsAppearanceSettings::from_stored(
                            s.lyrics_appearance.as_ref(),
                        ),
                    );
                }
                page.lyric_hint.pending = self.lyric_editor.is_none()
                    && !s
                        .lyrics_presets
                        .as_ref()
                        .and_then(|v| v["introSeen"].as_bool())
                        .unwrap_or(false);
                if playing_open {
                    page.stage.page_background_ink = player_background_ink;
                    page.stage.mv_dark_text = mv_dark_text;
                    page.stage.background_color = color
                        .as_deref()
                        .and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok());
                    page.stage.background_image = picture.clone();
                }
                page.stage.backdrop = live_np_backdrop;
                page.stage.fluid = live_np_fluid;
                page.stage.layout = s.now_playing_layout;
                page.stage.full_motion = motion_ms == 280;
                page.stage.motion_off = motion_ms == 0;
            });
        }
        let page_owns_chrome = playing_open && self.playing_music.read(cx).shows_apple_page();
        let custom_layout = theme_snapshot.effective_shell_layout().cloned();
        let nav_style_override = theme_snapshot
            .runtime
            .modes
            .navigation
            .as_ref()
            .and_then(|n| n.style)
            .map(twilight_shell::side_menu::side_menu_style_from_theme);
        self.shell.update(cx, |sh, _| {
            sh.default_home_ambient_allowed = default_home_ambient_allowed;
            sh.background_color = color;
            sh.background_image = picture;
            sh.background_bitmap = bitmap;
            sh.background_effect = effect;
            sh.model.custom_layout = custom_layout;
            sh.model.side_menu_style = nav_style_override.unwrap_or_default();
            sh.model.liquid_glass_chrome = liquid_glass_chrome;
            sh.model.appearance_live_window = appearance_live_window;
            sh.model.secondary_page = secondary_page;
            sh.model.window.has_player_bar = !hide_player_bar;
            sh.model.window.page_owns_chrome = page_owns_chrome;
            sh.model.player_bar_mode = bar_mode;
            sh.model.bar_motion_ms = motion_ms;
            sh.model.system_reduced_motion = system_reduced;
            if let Some(b) = bar {
                b.apply_shell(&mut sh.model, bar_mode);
                sh.model.player_bar_materials = Some(b.materials);
            }
            sh.model.can_go_back = can_back;
            sh.model.can_go_forward = can_fwd;
            sh.model.title_center_pills = center_pills;
            sh.sync_ui_metrics();
            sh.sync_liquid_surface_tone_with_theme(Some(&theme_snapshot));
        });
    }

    pub(crate) fn apply_theme_selection(
        &mut self,
        selection: twilight_theme::ThemeSelection,
        user_profile: Option<twilight_theme::ThemeProfileV2>,
        mode: ThemeMode,
        menu_open: bool,
        cx: &mut Context<Self>,
    ) {
        let preset = match &selection {
            twilight_theme::ThemeSelection::Builtin { id } => *id,
            _ => user_profile
                .as_ref()
                .and_then(|p| p.source.as_ref())
                .map(|s| s.preset_id)
                .unwrap_or(self.preset_id),
        };
        self.preset_id = preset;
        self.theme_mode = mode;
        ActiveThemeState::update_global(cx, |theme| {
            if theme.selection != selection {
                theme.clear_workshop();
            }
            theme.selection = selection.clone();
            theme.user_profile = user_profile;
            theme.mode = mode;
            if let Some(rt) = &self.runtime {
                let s = rt.app().settings().snapshot();
                theme.preference_accents = Some([s.light_accent_color, s.dark_accent_color]);
            }
        });
        let tone = cx.global::<ActiveThemeState>().tone;
        let effective = if tone == ThemeTone::Dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.shell.update(cx, |sh, _| {
            sh.model.preset_id = preset;
            sh.model.theme_mode = effective;
            sh.model.menu_open = menu_open;
        });
        self.local_pages.update(cx, |lp, _| {
            lp.model.preset_id = preset;
            lp.model.theme_mode = effective;
        });
        self.playing_music.update(cx, |pm, _| {
            pm.model.theme_mode = effective;
        });
        if let Ok(mut guard) = self.shared.lock() {
            guard.appearance_workspace.selected_preset_id = match &selection {
                twilight_theme::ThemeSelection::Builtin { id } => {
                    twilight_ui::workspaces::appearance_workspace::builtin_preset_source_key(
                        id.as_str(),
                    )
                }
                twilight_theme::ThemeSelection::User { id } => format!("profile:{id}"),
                twilight_theme::ThemeSelection::Plugin {
                    plugin_id,
                    theme_id,
                } => format!("plugin:{plugin_id}:{theme_id}"),
            };
            guard.appearance_workspace.tone = tone;
        }
        self.sync_shell_chrome(cx);
    }

    pub(crate) fn apply_theme_and_menu(
        &mut self,
        preset: BuiltInThemePresetId,
        mode: ThemeMode,
        menu_open: bool,
        cx: &mut Context<Self>,
    ) {
        let change_preset = self.preset_id != preset || self.is_tour_mode;
        if change_preset {
            self.apply_theme_selection(
                twilight_theme::ThemeSelection::Builtin { id: preset },
                None,
                mode,
                menu_open,
                cx,
            );
        } else {
            let cur_sel = cx.global::<ActiveThemeState>().selection.clone();
            let cur_prof = cx.global::<ActiveThemeState>().user_profile.clone();
            self.apply_theme_selection(cur_sel, cur_prof, mode, menu_open, cx);
        }
    }
}
