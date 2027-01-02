use super::*;

impl TwilightDesktopApp {
    pub(super) fn dispatch_app_event(
        &mut self,
        event: AppEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AppEvent::SdkCollection(action) => match action {
                sdk_collection::Command::Settings if self.sdk_collection.is_some() => {
                    self.open_rhine_console(Some(rhine_console::Panel::Settings), cx)
                }
                sdk_collection::Command::Exit if self.sdk_collection.is_some() => {
                    self.sdk_collection = None;
                    self.set_active_tool(None, cx);
                    if let Some(f) = self.sdk_return_focus.take() {
                        f.focus(window, cx)
                    } else {
                        self.focus_handle.focus(window, cx)
                    }
                    cx.notify();
                }
                _ => {}
            },
            AppEvent::RhineWindow(action) => match action {
                rhine_window::Command::Back if self.sdk_collection.is_some() => push_event(
                    &self.event_queue,
                    AppEvent::SdkCollection(sdk_collection::Command::Exit),
                ),
                rhine_window::Command::Back => self.request_rhine_exit(cx),
                rhine_window::Command::Minimize => {
                    self.handle_shell_action(ShellAction::WindowMinimize, window, cx)
                }
                rhine_window::Command::Maximize => {
                    self.handle_shell_action(ShellAction::WindowMaximizeOrRestore, window, cx)
                }
                rhine_window::Command::Close => {
                    self.handle_shell_action(ShellAction::WindowClose, window, cx)
                }
            },
            AppEvent::RhineConsole(command) => self.open_rhine_console(
                match command {
                    rhine_console::Command::Open(panel) => Some(panel),
                    rhine_console::Command::Close => None,
                },
                cx,
            ),
            AppEvent::LocalDomainEvent(e) => self.handle_local_domain_event(e, cx),
            AppEvent::WindowDomainEvent(e) => self.handle_window_domain_event(e, window, cx),
            AppEvent::DspDomainEvent(e) => self.handle_dsp_domain_event(e, cx),
            AppEvent::SettingsDomainEvent(e) => self.handle_settings_domain_event(e, window, cx),
            AppEvent::AppearanceDomainEvent(e) => self.handle_appearance_domain_event(e, cx),
            AppEvent::PluginsDomainEvent(e) => {
                let refresh_widgets = matches!(
                    e,
                    plugins_controller::Event::PluginsHydrated { .. }
                        | plugins_controller::Event::ToggleFinished { .. }
                        | plugins_controller::Event::InstallCommitted { .. }
                        | plugins_controller::Event::UninstallFinished { .. }
                        | plugins_controller::Event::UpdateAllFinished(_)
                );
                self.handle_plugins_domain_event(e, cx);
                if refresh_widgets {
                    self.refresh_sidebar_widgets(cx);
                }
            }
            AppEvent::ShellNotices(e) => self.handle_shell_notices_event(e, window, cx),
            e @ (AppEvent::ArtistIdentityLoaded { .. }
            | AppEvent::PlaylistMigrationFinished(_)
            | AppEvent::TrackContextReady(..)
            | AppEvent::TrackContextFinished { .. }
            | AppEvent::ShelfPinFinished(_)
            | AppEvent::PlaylistCreated(..)
            | AppEvent::PlaylistMutationFinished(..)
            | AppEvent::AlbumAction(_)
            | AppEvent::AlbumRating(..)
            | AppEvent::Archive(_)
            | AppEvent::ArchiveIdentity(_)
            | AppEvent::Release(_)
            | AppEvent::Versions(_)
            | AppEvent::AlbumTags(_)
            | AppEvent::AlbumPreference(..)
            | AppEvent::SavedPlaylistPlaybackFinished(..)
            | AppEvent::PlaylistPlaybackFinished(_)
            | AppEvent::AggregateLabels(..)) => self.dispatch_local_event(e, cx),
            e @ (AppEvent::NavigationSaved(_)
            | AppEvent::PaletteSearchFinished(..)
            | AppEvent::PalettePlaylistsFinished(..)
            | AppEvent::PaletteCommandFinished(..)
            | AppEvent::WorkspaceFinished { .. }
            | AppEvent::QueueUndoFinished { .. }
            | AppEvent::QueueRowEdited { .. }
            | AppEvent::PlayingLyricsLoading(..)
            | AppEvent::PlayingLyricsReady(..)
            | AppEvent::CoverColorReady(..)
            | AppEvent::Playing(_)
            | AppEvent::LyricEditor(_)
            | AppEvent::LyricDeck(_)
            | AppEvent::MiniPreferencesChanged
            | AppEvent::MiniCommand(_)
            | AppEvent::LyricsTransport(_)
            | AppEvent::ShowDesktopLyrics(_)
            | AppEvent::ShowMiniPlayer(_)) => self.dispatch_window_event(e, window, cx),
            e @ (AppEvent::ProfileRouteChanged
            | AppEvent::SignalAvailability(_)
            | AppEvent::OutputDeckReady(_)
            | AppEvent::DspDeckSaved(_)
            | AppEvent::SignalSwitched(_)
            | AppEvent::DspSelectTab(_)
            | AppEvent::DspSelectNode(_)
            | AppEvent::DspSelectBand(_)
            | AppEvent::DspSearchOpra(_)
            | AppEvent::DspDropdown(_)
            | AppEvent::DspRevert
            | AppEvent::DspApply
            | AppEvent::DspToggleEnabled(_)
            | AppEvent::DspToggleEq(_)
            | AppEvent::DspSetEqMode(_)
            | AppEvent::DspSetEqPreamp(_)
            | AppEvent::DspUpdateEqBand(..)
            | AppEvent::DspApplyPreset(_)
            | AppEvent::DspToggleNode(..)
            | AppEvent::DspMoveNode(..)
            | AppEvent::DspAddNode(_)
            | AppEvent::DspRemoveNode(_)
            | AppEvent::DspParams(..)
            | AppEvent::DspApplyOpra(_)
            | AppEvent::OpenDspTool) => self.dispatch_dsp_event(e, cx),
            e @ (AppEvent::AudioRouteSaved(_)
            | AppEvent::OnboardingOpen
            | AppEvent::OnboardingResult(_)
            | AppEvent::SettingsTarget(..)
            | AppEvent::SettingsSearchKey(_)
            | AppEvent::SettingsSearchHover(_)
            | AppEvent::SettingsSection(_)
            | AppEvent::SettingsSearch(_)
            | AppEvent::AddLibraryFolder
            | AppEvent::SetLibraryFolders(_)
            | AppEvent::RemoveLibraryFolder(_)
            | AppEvent::ScanLibrary
            | AppEvent::SetSleepDefault(..)
            | AppEvent::SetGenreSeparators(_)
            | AppEvent::RequestBpmClear
            | AppEvent::ConfirmBpmClear
            | AppEvent::BpmClearFinished(_)
            | AppEvent::RequestLibraryReset(_)
            | AppEvent::ConfirmLibraryReset(_)
            | AppEvent::LibraryResetFinished(_)
            | AppEvent::MetadataLegacyRead(_)
            | AppEvent::MetadataLegacyCompleted(_)
            | AppEvent::MetadataConsent(_)
            | AppEvent::MetadataPolicy(..)
            | AppEvent::MusicMetadata(_)
            | AppEvent::ToggleLibraryDiagnostics
            | AppEvent::ControlLibraryScan(_)
            | AppEvent::GeneralSettings(_)
            | AppEvent::WindowLifecycle(_)
            | AppEvent::SettingsToggleBool(..)) => self.dispatch_settings_event(e, window, cx),
            e @ (AppEvent::BarEdited(_)
            | AppEvent::BarDiscard
            | AppEvent::AppearanceTab(_)
            | AppEvent::AppearanceTone(_)
            | AppEvent::AppearancePreset(_)
            | AppEvent::AppearancePart(_)
            | AppEvent::AppearanceDomain(_)
            | AppEvent::AppearanceCoverAccent(_)
            | AppEvent::AppearanceCamera(_)
            | AppEvent::AppearanceUndo
            | AppEvent::AppearanceRedo
            | AppEvent::AppearanceSave) => self.dispatch_appearance_event(e, cx),
            e @ (AppEvent::Plugin(_) | AppEvent::Rhine(_)) => self.dispatch_plugins_event(e, cx),
            AppEvent::RhineHostUi(request) => {
                // The shared handler validates either a live HTML mount or the
                // current Rhine session before performing any UI operation.
                rhine_host_services::handle_ui(self, request, window, cx);
            }
            AppEvent::RuntimeError(error) => self.report_error(error, cx),
            AppEvent::ReceiverTransportChanged(result) => {
                if let Some(rt) = self.runtime.clone()
                    && let Some(state) = rt.app().playback().try_snapshot()
                {
                    self.project_playback_clock(&rt, &state, false, None, cx);
                }
                if let Err(e) = result {
                    self.report_error(format!("投送操作失败：{e}"), cx);
                }
                self.sync_cast_deck_bridge(cx);
            }
            AppEvent::AudioCommandFinished(receipt) => {
                if let Some(completion) = self.audio_commands.complete(receipt) {
                    let result = match completion {
                        audio_commands::Completion::Playback(result) => result,
                        audio_commands::Completion::QueueEdit(queue_id, result) => {
                            self.dispatch_window_event(
                                AppEvent::QueueRowEdited { queue_id, result },
                                window,
                                cx,
                            );
                            return;
                        }
                    };
                    match result {
                        Ok(Some(rate)) => self.shell.update(cx, |shell, cx| {
                            shell.model.hifi.playback_rate = rate;
                            cx.notify();
                        }),
                        Ok(None) => {}
                        Err(error) => self.report_error(error, cx),
                    }
                    if let Some(rt) = self.runtime.clone()
                        && let Some(state) = rt.app().playback().try_snapshot()
                    {
                        self.project_playback_clock(&rt, &state, false, None, cx);
                    }
                    self.sync_secondary_windows(cx);
                }
            }
            AppEvent::ExternalImport(sig) => self.import_signal(sig, window, cx),
            AppEvent::ProviderRegistryReady => {
                if !self.is_tour_mode {
                    let page = self.shell.read(cx).model.active_page_id.clone();
                    self.enter_provider_route(&page, None, cx);
                    if page == "recent" {
                        self.provider_library
                            .update(cx, |v, cx| v.refresh_recent(cx));
                    }
                    if page == "search" {
                        self.start_search_page(false, cx);
                    }
                    self.refresh_sidebar_widgets(cx);
                }
            }
            AppEvent::RuntimeRecovered => {
                self.runtime_error = None;
                self.dismiss_runtime_error_notice();
            }
            AppEvent::OpenAssociatedFiles(files) => self.handle_open_associated_files(files, cx),
            AppEvent::AssociatedAudioEnqueued(result) => match result {
                Ok(()) => {
                    if let Some(rt) = self.runtime.clone() {
                        self.refresh_playback(&rt, cx);
                    }
                }
                Err(error) => self.report_error(format!("打开音频文件失败：{error}"), cx),
            },
            AppEvent::EnsureActiveTool(tool) => self.set_active_tool(Some(tool), cx),
            AppEvent::RetryRuntime => self.retry_runtime(cx),
            AppEvent::Shell(action) => {
                if matches!(&action, ShellAction::QueueAddEntryToPlaylist { .. }) {
                    let trigger = window.focused(cx);
                    self.dialogs_host
                        .update(cx, |host, _| host.queue_playlist_return_focus = trigger);
                }
                self.handle_shell_action(action, window, cx)
            }
            AppEvent::HomeSignalRead(r) => self.finish_home_signal(r, cx),
            AppEvent::Local(action) => {
                // The activated home control unmounts with its page. Give key events
                // the window root (the renderer body), rather than the vanished button.
                if matches!(
                    action,
                    LocalPagesAction::OpenImportSettings | LocalPagesAction::HomeShelfRoute(_)
                ) {
                    window.focus(&self.focus_handle, cx);
                }
                self.handle_local_action(action, cx);
            }
            AppEvent::StreamingDetailFinished(request, result) => {
                self.finish_search_detail(request, result, cx)
            }
            AppEvent::StreamingSearchFinished(request, result) => {
                self.finish_search_page(request, result, cx)
            }
            AppEvent::LocalSearchPlaybackFinished(request, result) => {
                self.finish_view_play_request(request);
                if request == self.search_request {
                    match result {
                        Ok(()) => {
                            if let Some(rt) = self.runtime.clone() {
                                self.refresh_playback(&rt, cx);
                            }
                        }
                        Err(error) => self.report_error(format!("播放失败：{error}"), cx),
                    }
                }
            }
            AppEvent::SearchRemovalFinished(request, report) => {
                self.finish_search_removal(request, report, cx)
            }
            AppEvent::StreamingCommandFinished(request, favorites_changed, result) => {
                self.finish_search_command(request, favorites_changed, result, cx)
            }
            AppEvent::Dialogs(DialogsAction::Onboarding(serial, action)) => {
                self.onboarding_action(serial, action, window, cx)
            }
            AppEvent::Dialogs(DialogsAction::Versions(
                twilight_pages::version_manager::Intent::TrackInfoBackKey,
            )) => {
                let m = &self.dialogs_host.read(cx).model;
                if m.active_dialog == Some(DialogKind::MusicVersions)
                    && m.versions.embedded
                        == Some(twilight_pages::version_manager::EmbeddedHost::TrackInfo)
                    && !self.versions.saving()
                {
                    if self.shell.read(cx).model.can_go_back {
                        self.versions.clear();
                        self.dialogs_host.update(cx, |h, _| {
                            h.model.active_dialog = Some(DialogKind::TrackInfo)
                        });
                        self.handle_dialog_action(DialogsAction::DismissModal, cx);
                        self.handle_shell_action(ShellAction::NavigateBack, window, cx);
                        window.focus(&self.focus_handle, cx);
                    } else {
                        self.close_embedded_versions(cx);
                    }
                }
            }
            AppEvent::Dialogs(DialogsAction::Archive(
                g,
                twilight_pages::dialogs::task_archive::Action::NoticeAction(id),
            )) if id.starts_with("global-notice:") => {
                if self.dialogs_host.read(cx).model.task_center_open
                    && self.archive.model.generation == g
                    && self
                        .archive
                        .model
                        .notices
                        .iter()
                        .any(|r| r.id == id && r.action_label.is_some() && !r.action_pending)
                    && let Some(raw) = id
                        .strip_prefix("global-notice:")
                        .and_then(|s| s.parse().ok())
                {
                    self.run_global_notice_action(raw, window, cx);
                }
            }
            AppEvent::Dialogs(action) => {
                let transition_owns_focus = self.dialogs_host.read(cx).motion.mounted();
                let previous_dialog = self.dialogs_host.read(cx).model.active_dialog;
                self.handle_dialog_action(action, cx);
                if !transition_owns_focus
                    && previous_dialog.is_some()
                    && self.dialogs_host.read(cx).model.active_dialog.is_none()
                {
                    if previous_dialog == Some(DialogKind::QueueAddToPlaylist) {
                        if let Some(trigger) = self
                            .dialogs_host
                            .read(cx)
                            .queue_playlist_return_focus
                            .clone()
                        {
                            window.focus(&trigger, cx);
                        }
                    } else if previous_dialog == Some(DialogKind::TrackInfo) {
                        if let Some(trigger) =
                            self.dialogs_host.read(cx).track_info_return_focus.clone()
                        {
                            window.focus(&trigger, cx);
                        }
                    } else {
                        window.focus(&self.focus_handle, cx);
                    }
                }
            }
            AppEvent::ProviderAccounts(signal) => self.account_event(signal, cx),
            AppEvent::DiscoveryPage(signal) => self.discovery_event(signal, cx),
            AppEvent::ArtistProfile(signal) => self.artist_profile_action(signal, cx),
            AppEvent::CloudLibrary(signal) => self.cloud_event(signal, cx),
            AppEvent::ProviderLibrary(signal) => match signal {
                crate::provider_library::Signal::Chrome => self.sync_shell_chrome(cx),
                crate::provider_library::Signal::Movie(id) => self.show_provider_movie(&id, cx),
                crate::provider_library::Signal::TrackInfo(track) => {
                    self.open_provider_track_info(track, cx)
                }
                crate::provider_library::Signal::HistoryArtist { key, name } => self
                    .handle_local_action(
                        key.map(LocalPagesAction::OpenArtist)
                            .unwrap_or(LocalPagesAction::OpenArtistByName(name)),
                        cx,
                    ),
                crate::provider_library::Signal::ProviderCredit { track, artist } => {
                    self.open_table_credit(track, artist, cx)
                }
                crate::provider_library::Signal::RecentEdit {
                    action,
                    ticket,
                    rows,
                    revision,
                } => {
                    if !self.provider_library.read(cx).has_recent_selection(&ticket) {
                        return;
                    }
                    use crate::provider_library::RecentLocalAction as Action;
                    match action {
                        Action::Loudness => self.open_loudness_scope(
                            Some(rows.into_iter().map(|r| r.id).collect()),
                            cx,
                        ),
                        Action::Tags => self.open_recent_file_tags(
                            rows.into_iter().map(|r| r.id).collect(),
                            revision,
                            cx,
                        ),
                        Action::Remove | Action::Trash => self.start_recent_removal(
                            if action == Action::Trash {
                                library_removal::Mode::Trash
                            } else {
                                library_removal::Mode::Library
                            },
                            &rows,
                            ticket,
                            cx,
                        ),
                    }
                }
                crate::provider_library::Signal::HistoryAlbum { source, track_id } => {
                    let result=self.runtime.as_ref().map(|rt|rt.app().db().read(|conn|{
                        let mut statement=conn.prepare("SELECT album_key FROM tracks WHERE source=?1 AND id=?2 AND trim(album)<>''")?;
                        let mut rows=statement.query([&source,&track_id])?;
                        Ok(rows.next()?.map(|row|row.get::<_,String>(0)).transpose()?)
                    }));
                    match result {
                        Some(Ok(Some(key))) => {
                            self.handle_local_action(LocalPagesAction::OpenAlbum(key), cx)
                        }
                        Some(Err(error)) => self.report_error(error.to_string(), cx),
                        _ => self.report_error("此歌曲已不在曲库中，请刷新后重试".into(), cx),
                    }
                }
                crate::provider_library::Signal::Login => self.show_accounts(
                    self.provider_library.read(cx).active_provider_id(),
                    false,
                    cx,
                ),
                crate::provider_library::Signal::Error(e) => self.report_error(e, cx),
            },
            AppEvent::Streaming(StreamingAction::PickSearchNcmPlaylist) => {
                self.open_search_playlist_editor(window, cx)
            }
            AppEvent::Streaming(StreamingAction::BatchDeleteLocalSelected)
                if !self.is_tour_mode =>
            {
                self.confirm_search_removal(window, cx)
            }
            AppEvent::Streaming(action) => self.handle_streaming_action(action, cx),
            AppEvent::Login(action) => self.handle_login_action(action, cx),
            AppEvent::RadioPodcast(action) => self.handle_radio_action(action, cx),
            AppEvent::RadioResult(view, submitted, notice, draft) => {
                self.finish_radio(*view, submitted, notice, draft, cx)
            }
            AppEvent::RadioDirectory(gen_id, rows) => self.finish_radio_directory(gen_id, rows, cx),
            AppEvent::NetworkResult(result) => self.finish_network(*result, cx),
            AppEvent::ZoneResult(generation, result) => self.finish_zones(generation, *result, cx),
            AppEvent::Network(action) => self.handle_network_action(action, cx),
            AppEvent::Zones(action) => self.handle_zones_action(action, cx),
            AppEvent::QueuePlaylistSaved { epoch, result } => {
                self.finish_queue_save_playlist(epoch, result, cx)
            }
            AppEvent::QueuePlaylist(event) => self.handle_queue_playlist_event(event, cx),
            AppEvent::NcmPlaylistSubmitted { is_create, result } => {
                self.finish_ncm_playlist_submitted(is_create, result, cx);
            }
        }
    }

    pub(crate) fn report_error(&mut self, error: String, cx: &mut Context<Self>) {
        if self.runtime_error.as_ref() != Some(&error) {
            warn!(%error, "desktop operation failed");
            self.runtime_error = Some(error.clone());
            let eq = self.event_queue.clone();
            let req = twilight_ui::overlays::GlobalNoticeRequest::new(
                twilight_ui::overlays::ToastKind::Error,
                error,
            )
            .dedupe_key("runtime-error")
            .sticky(true)
            .fresh(true)
            .action("重试", move |_, _| {
                push_event(&eq, AppEvent::RetryRuntime);
            });
            self.push_global_notice(req, cx);
            cx.notify();
        }
    }

    pub(crate) fn retry_runtime(&mut self, cx: &mut Context<Self>) {
        crate::desktop_session::request(cx, SessionCommand::RetryRuntime);
        self.runtime_error = None;
        self.dismiss_runtime_error_notice();
        self.refresh_library(cx);
    }

    fn handle_open_associated_files(
        &mut self,
        files: Vec<twilight_win32::window_ops::AssociatedFileEntry>,
        cx: &mut Context<Self>,
    ) {
        use twilight_win32::window_ops::AssociatedFileKind;

        if files.is_empty() || self.is_tour_mode {
            return;
        }
        let mut media_entries = Vec::new();
        for entry in files {
            match entry.kind {
                AssociatedFileKind::Audio | AssociatedFileKind::Cue => {
                    media_entries.push(entry);
                }
                AssociatedFileKind::Plugin => {
                    let Some(rt) = self.runtime.clone() else {
                        self.report_error("后台服务尚未就绪，无法安装 .tep 扩展包".into(), cx);
                        continue;
                    };
                    self.set_active_tool(Some(TitleBarTool::Plugins), cx);
                    let eq = self.event_queue.clone();
                    let path = entry.path;
                    gpui_tokio::Tokio::spawn(cx, async move {
                        match rt.preview_tep_install(&path).await {
                            Ok(preview) => {
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(
                                        plugins_controller::Event::InstallPreviewReady {
                                            plugin_id_hint: None,
                                            result: Ok(preview),
                                        },
                                    ),
                                );
                            }
                            Err(plugin_err) => {
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(
                                        plugins_controller::Event::InstallPreviewReady {
                                            plugin_id_hint: None,
                                            result: Err(plugin_err.to_string()),
                                        },
                                    ),
                                );
                            }
                        }
                    })
                    .detach();
                }
                AssociatedFileKind::Theme => {
                    self.set_active_tool(Some(TitleBarTool::Appearance), cx);
                    let res = std::fs::read(&entry.path)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| {
                            twilight_theme::parse_theme_archive_bytes(&bytes)
                                .map_err(|e| e.to_string())
                                .map(|parsed| {
                                    appearance_controller::ThemeImportPayload::UserArchive {
                                        profile: parsed.profile,
                                        assets: parsed.asset_bytes.into_iter().collect(),
                                    }
                                })
                        });
                    push_event(
                        &self.event_queue,
                        AppEvent::AppearanceDomainEvent(
                            appearance_controller::Event::ThemeImported(res),
                        ),
                    );
                }
            }
        }

        if media_entries.is_empty() {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.report_error("后台服务尚未就绪，无法播放音频文件".into(), cx);
            return;
        };
        let seen = rt.app().playback().try_snapshot();
        let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let eq_partial = eq.clone();
            let res = tokio::task::spawn_blocking(move || {
                let (items, errors) = build_associated_queue_items_with_errors(&media_entries);
                if items.is_empty() {
                    if !errors.is_empty() {
                        return Err(errors.join("; "));
                    }
                    return Ok(());
                }
                if rt.app().playback().native().is_none() {
                    return Err("音频引擎不可用，无法开始播放".into());
                }
                let expected = seen.unwrap_or_else(|| rt.app().playback().snapshot());
                rt.app()
                    .playback()
                    .play_opened_files(&expected, &items)
                    .map_err(|e| e.to_string())?;
                if !errors.is_empty() {
                    push_event(
                        &eq_partial,
                        AppEvent::RuntimeError(format!(
                            "部分音频文件打开失败：{}",
                            errors.join("; ")
                        )),
                    );
                }
                Ok::<(), String>(())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(&eq, AppEvent::AssociatedAudioEnqueued(res));
        })
        .detach();
    }
}
