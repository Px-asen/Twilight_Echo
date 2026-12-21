use super::*;

impl TwilightDesktopApp {
    pub(super) fn write_audit_state(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(path) = &self.audit_path else {
            return;
        };
        let Ok(state) = self.shared.lock() else {
            return;
        };
        let bounds = window.viewport_size();
        let mut audit_data = serde_json::json!({
            "pid": std::process::id(),
            "page": if state.accounts_open{"login"}else{&state.active_page_id},
            "tool": state.active_tool.map(|tool| format!("{tool:?}")),
            "settingsSection": state.settings_workspace.active_section,
            "windowLifecycle": state.settings_workspace.window_lifecycle,
            "trackActivation":state.settings_workspace.track_activation_mode,
            "homePageMode":self.local_pages.read(cx).model.home_page_mode,
            "searchQuery":self.local_pages.read(cx).model.search_query,
            "settingsSearch":state.settings_workspace.search_query,
            "language":state.settings_workspace.language,
            "languageUi":state.settings_workspace.language_ui,
            "settingsSearchSelected":state.settings_workspace.search_selected,
            "settingsAnchor":state.settings_workspace.active_anchor,
            "selection":self.local_pages.read(cx).selection.selected_ranges,
            "trackContext":self.track_context.as_ref().map(|context|serde_json::json!({"trackId":context.clicked.id,"count":context.tracks.len(),"usesSelection":context.uses_selection})),
            "dialog":self.dialogs_host.read(cx).model.active_dialog.map(|kind|if kind==DialogKind::PlaylistAction {self.dialogs_host.read(cx).model.playlist_dialog_mode.title()} else {kind.title()}),
            "playlistSavePending":self.dialogs_host.read(cx).model.playlist_save_pending,
            "playlists":self.local_pages.read(cx).model.playlists,
            "localRoute":self.local_pages.read(cx).model.route,
            "detailSection":self.local_pages.read(cx).model.detail_section,
            "selectedPlaylist":self.local_pages.read(cx).model.selected_playlist,
            "playlistView":self.playlist_view.as_ref().map(|view|serde_json::json!({"id":view.playlist.id,"count":view.entry_ids.len(),"revision":view.playlist.revision,"duration":view.total_duration})),
            "playlistPlaybackPending":self.local_pages.read(cx).model.playlist_playback_pending,
            "diagnosticsOpen": state.settings_workspace.library_diagnostics_open,
            "metadataOpen": state.settings_workspace.music_metadata.open,
            "libraryFolders": state.settings_workspace.library_folders,
            "watchLibrary": state.settings_workspace.watch_library,
            "genreSeparators": state.settings_workspace.genre_separators,
            "genres": self.local_pages.read(cx).model.genres,
            "activeGenre": self.local_pages.read(cx).model.active_genre,
            "menuOpen": self.shell.read(cx).model.menu_open,
            "resetPending": state.settings_workspace.library_reset_pending,
            "resetMessage": state.settings_workspace.library_reset_message,
            "scan": self.runtime.as_ref().map(|rt| rt.app().scan_service().snapshot()),
            "libraryCount": self.library_view.as_ref().and_then(|view| view.lock().ok().map(|view| view.total())),
            "width": bounds.width.as_f32(), "height": bounds.height.as_f32(),
            "error": self.runtime_error,
            "hifi": &self.shell.read(cx).model.hifi,
            "homeEmpty": self.local_pages.read(cx).model.tracks.is_empty(),
            "elements": cx.try_global::<twilight_ui::audit::NativeUiAudit>().map(|audit| &audit.elements),
        });
        audit_data["movie"] = self.movie.audit();
        audit_data["lyricDeck"] = self.lyric_deck.read(cx).audit();
        audit_data["lyricDeck"]["hiddenForStyle"] =
            self.shell.read(cx).hifi_hidden_for_lyrics.into();
        audit_data["appearanceRuntime"] = serde_json::json!({"tone":cx.global::<ActiveThemeState>().tone,"accent":cx.global::<ActiveThemeState>().runtime.tokens.get("color.primary.500"),"background":self.shell.read(cx).background_color,"image":self.shell.read(cx).background_image});
        {
            let aw = &state.appearance_workspace;
            audit_data["appearanceWorkspace"] = serde_json::json!({
                "activeTab": format!("{:?}", aw.active_tab),
                "activePart": format!("{:?}", aw.active_part),
                "selectedPresetId": aw.selected_preset_id,
                "selectedPresetName": aw
                    .selected_profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .or_else(|| {
                        twilight_ui::workspaces::appearance_workspace::resolve_builtin_preset_from_key(
                            &aw.selected_preset_id,
                        )
                        .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| aw.selected_preset_id.clone()),
                "dirty": aw.dirty,
                "canUndo": aw.can_undo,
                "canRedo": aw.can_redo,
                "is3dPreview": aw.camera.exploded_3d,
                "backgroundCustomizerOpen": aw.background_customizer_open,
                "activeStudioDomain": format!("{:?}", aw.studio_domain),
                "workshopProjectId": aw.workshop.project.id,
                "workshopDiagnosticCount": aw.workshop.diagnostics.diagnostics.len(),
                "workshopErrorCount": aw.workshop.diagnostics.errors,
                "workshopAppliedId": aw.workshop_applied_id,
                "workshopLivePreview": aw.workshop_live_preview,
                "fontFamily": aw.font_family,
                "fontRendering": aw.font_rendering,
                "uiDensity": aw.ui_density,
            });
            audit_data["settingsAppearance"] =
                serde_json::json!(&state.settings_workspace.appearance);
        }
        {
            let value = &state.bar_preview;
            audit_data["barDraft"] = serde_json::json!({"mode":value.shape,"dirty":state.appearance_workspace.dirty,"material":value.materials[usize::from(self.theme_mode==ThemeMode::Dark)]});
        }
        {
            let page = self.playing_music.read(cx);
            let m = &page.model;
            audit_data["playingStage"] = serde_json::json!({"title":m.track_title,"cover":m.cover_url,"backdrop":page.stage.backdrop,
              "mastered":page.stage.is_artwork_ready(),"staticReady":page.stage.is_static_material_ready(),"read":format!("{:?}",page.stage.lyrics),"offset":m.lyric_offset_seconds,
              "lineCount":m.lines.len(),"firstLines":m.lines.iter().take(6).map(|l|serde_json::json!({"text":l.text,"translation":l.translation,"romanization":l.romanization,"time":l.start_sec})).collect::<Vec<_>>(),
              "position":m.position_sec,"duration":m.duration_sec,"timeChip":twilight_pages::playing_music::format_time_chip(m.position_sec, m.duration_sec),"active":page.controller.playhead.scroll_to_index,"generation":self.playing_lyrics.generation(),"source":self.playing_lyrics.source,"attempt":self.playing_lyrics.attempt,"occurrence":self.playing_lyrics.occurrence,"desktopRead":self.seed_bundle.desktop_lyrics_session.status});
        }
        let page = self.playing_music.read(cx);
        if page.model.visualizer_open {
            let v = page.instrument_metadata();
            audit_data["instrument"] = serde_json::json!({"title":page.model.track_title,"source":v.source,"quality":v.quality(),"fields":v.fields(),"metadataBpm":v.metadata_bpm,"readout":page.instrument_readout(),"levels":page.instrument_raw_levels(),"active":page.instrument_active(),"hasBar":self.shell.read(cx).model.window.has_player_bar});
        }
        {
            let sh = &self.shell.read(cx).model;
            let pb = &sh.playback;
            let stream_title_str = pb.stream_title.as_deref().unwrap_or("");
            audit_data["playback"] = serde_json::json!({
                "streamTitle": stream_title_str,
                "isLive": pb.is_live,
                "isRadio": pb.is_radio,
                "waveformBarCount": pb.waveform_peaks.len(),
            });
            audit_data["barRuntime"] = serde_json::json!({
                "mode": sh.player_bar_mode,
                "visibility": sh.player_bar_visibility,
                "revealed": sh.auto_hide_revealed,
                "spectrumLease": self.spectrum_lease_active,
                "streamTitle": stream_title_str,
                "presentation": twilight_shell::player_bar::resolve_player_bar_geometry(sh).presentation,
            });
        }
        {
            let d = &self.dialogs_host.read(cx).model;
            audit_data["metadataConsent"] = serde_json::json!(&d.metadata_consent);
            if let Some(m) = &d.onboarding {
                audit_data["onboarding"] = serde_json::json!(m);
            }
            if d.task_center_open {
                audit_data["taskArchive"] = serde_json::json!(&d.task_archive);
            }
        }
        audit_data["metadataSettings"] = serde_json::json!(state.settings_workspace.music_metadata);
        audit_data["searchLibraryDetail"]=self.search_library_target.as_ref().map(|target|serde_json::json!({"id":target.id,"kind":target.kind,"count":self.local_pages.read(cx).library_rows.as_ref().map(|source|source.total)})).unwrap_or_default();
        let album_model = &self.local_pages.read(cx).model;
        audit_data["albumMetadataPreview"] =
            serde_json::to_value(&album_model.album_metadata).unwrap_or_default();
        audit_data["albumRating"] =
            serde_json::to_value(&album_model.album_rating).unwrap_or_default();
        if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::MusicVersions) {
            audit_data["versions"] =
                serde_json::to_value(&self.dialogs_host.read(cx).model.versions)
                    .unwrap_or_default();
        }
        if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::AlbumMetadata) {
            let detail = &self.dialogs_host.read(cx).model.album_rating;
            audit_data["inspectorRating"] = serde_json::to_value(detail).unwrap_or_default();
            if let Some(detail) = detail {
                audit_data["albumRating"]["detail_tags"] =
                    serde_json::to_value(&detail.detail_tags).unwrap_or_default();
            }
            audit_data["releaseBrowser"] =
                serde_json::to_value(&self.dialogs_host.read(cx).model.release_browser)
                    .unwrap_or_default();
        }
        audit_data["albumRatingRevisions"] = serde_json::json!(self.rating_revision_audit());
        audit_data["catalogIndex"] = serde_json::json!(
            self.runtime
                .as_ref()
                .map(|rt| rt.app().catalog_index_status())
        );
        audit_data["albumView"] = serde_json::to_value(&album_model.album_view).unwrap_or_default();
        audit_data["analytics"] = crate::library_projection::build_analytics_audit_json(
            &album_model.analytics_v2,
            &album_model.analytics,
        );
        audit_data["maintenance"] =
            serde_json::to_value(&album_model.maintenance).unwrap_or_default();
        audit_data["maintenanceDialog"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.maintenance).unwrap_or_default();
        audit_data["ncmToplistsCount"] = album_model.ncm_toplists.len().into();
        audit_data["ncmToplistsLoading"] = album_model.ncm_toplists_loading.into();
        audit_data["albumActions"] = serde_json::json!({"all":album_model.album_all_favorited,"message":album_model.album_action_message,"pending":album_model.album_action_pending,"scopeCount":self.album_actions.count()});
        audit_data["playlistDialogError"] = self
            .dialogs_host
            .read(cx)
            .model
            .playlist_dialog_error
            .clone()
            .into();
        audit_data["playlistSearch"] = self
            .local_pages
            .read(cx)
            .model
            .playlist_search_query
            .clone()
            .into();
        audit_data["navigationEditor"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.navigation_editor)
                .unwrap_or_default();
        audit_data["playlistMigration"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.playlist_migration)
                .unwrap_or_default();
        audit_data["artistIdentity"] =
            serde_json::to_value(&self.local_pages.read(cx).model.artist_identity)
                .unwrap_or_default();
        audit_data["queue"] =
            serde_json::to_value(&self.shell.read(cx).model.queue).unwrap_or_default();
        audit_data["queueWorkspace"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.queue_workspace)
                .unwrap_or_default();
        audit_data["commandPalette"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.command_palette)
                .unwrap_or_default();
        audit_data["dspRack"] = serde_json::to_value(&state.dsp_workspace).unwrap_or_default();
        if self.shell.read(cx).model.window.mv_cinema_active {
            let p = window.mouse_position();
            audit_data["cinemaInput"] = serde_json::json!({"hover":window.is_window_hovered(),"point":[f32::from(p.x),f32::from(p.y)],"shown":self.shell.read(cx).model.window.mv_cinema_revealed,"active":window.is_window_active()});
        }
        if state.active_page_id == "playlists"
            && let Some(v) = &self.playlist_view
            && let Some(a) = &v.aggregate
        {
            audit_data["aggregateDetail"] = serde_json::json!({"name":v.playlist.name,"error":self.local_pages.read(cx).aggregate_error,"rows":v.entry_ids.len(),"counts":a.counts,"hidden":a.hidden,"selected":a.rows.first().map(|r|&r.selected_source)});
        }
        audit_data["externalImport"] = self.external_import.read(cx).observed();
        audit_data["importedDetail"] = self.external_detail.read(cx).observed();
        audit_data["providerAccounts"] = self.provider_accounts.read(cx).observed();
        audit_data["artistProfile"] = self.artist_profile.read(cx).observed();
        audit_data["discoveryPages"] = self.discovery_pages.read(cx).observed();
        audit_data["cloudLibrary"] = self.cloud_library.read(cx).observed();
        audit_data["providerLibrary"] = self.provider_library.read(cx).observed();
        if let Some(rt) = &self.runtime
            && let Some(st) = rt.app().playback().try_snapshot()
        {
            audit_data["currentFavorite"] = serde_json::to_value(
                rt.observe_favorite(st.window.as_ref().and_then(|w| w.current.as_ref())),
            )
            .unwrap_or_default();
        }
        audit_data["streaming"] = serde_json::to_value(&state.streaming).unwrap_or_default();
        audit_data["commandQuery"] = self
            .dialogs_host
            .read(cx)
            .model
            .command_query
            .clone()
            .into();
        audit_data["network"] = serde_json::json!({"profiles":state.network_sources.profiles,"loading":state.network_sources.loading,"notice":state.network_sources.notice,"error":state.network_sources.error,"formOpen":state.network_sources.form.show_create_form});
        if self.settings_audio_visible
            && let Some(views) = &state.settings_audio_panels
        {
            audit_data["settingsAudio"] = serde_json::json!({"profiles":views[0].read(cx).observed(),"bridge":views[1].read(cx).observed()});
        }
        audit_data["outputExtras"] = self.output_extras.read(cx).observed();
        audit_data["dspDeck"] = serde_json::json!(self.shell.read(cx).model.hifi.dsp);
        audit_data["remoteRunning"] = state.zones.remote.running.into();
        audit_data["navigationPages"] =
            serde_json::to_value(&self.shell.read(cx).model.pages).unwrap_or_default();
        audit_data["expandedGroups"] =
            serde_json::to_value(&self.shell.read(cx).model.expanded_groups).unwrap_or_default();
        let data = audit_data.to_string();
        if data != self.last_audit {
            if let Err(error) = write_audit_file_atomic(path, "frame.tmp", &data) {
                warn!(%error, "cannot write application audit state");
            } else {
                self.last_audit = data;
            }
        }
    }
}

pub(crate) fn write_audit_file_atomic(
    path: &std::path::Path,
    tmp_extension: &str,
    data: &str,
) -> std::io::Result<()> {
    let pending = path.with_extension(tmp_extension);
    write_audit_file_atomic_with(path, &pending, data, |tmp, dst, body| {
        fs::write(tmp, body)?;
        fs::rename(tmp, dst)
    })
}

pub(crate) fn write_audit_file_atomic_with<F>(
    path: &std::path::Path,
    pending: &std::path::Path,
    data: &str,
    mut write_and_rename: F,
) -> std::io::Result<()>
where
    F: FnMut(&std::path::Path, &std::path::Path, &str) -> std::io::Result<()>,
{
    const BACKOFF_MS: [u64; 3] = [1, 2, 4];
    for attempt in 0..=BACKOFF_MS.len() {
        match write_and_rename(pending, path, data) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let retryable = err.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(err.raw_os_error(), Some(5 | 32));
                if retryable && attempt < BACKOFF_MS.len() {
                    std::thread::sleep(Duration::from_millis(BACKOFF_MS[attempt]));
                    continue;
                }
                let _ = fs::remove_file(pending);
                return Err(err);
            }
        }
    }
    unreachable!()
}
