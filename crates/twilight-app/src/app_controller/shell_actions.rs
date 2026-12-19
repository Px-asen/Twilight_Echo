use super::*;

impl TwilightDesktopApp {
    pub(super) fn handle_shell_action(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ShellAction::QueueSavePlaylist => self.open_queue_save_playlist_dialog(cx),
            a @ (ShellAction::OpenNavigationEditor
            | ShellAction::QueueUndo { .. }
            | ShellAction::QueueOpenSessions
            | ShellAction::ToggleDesktopLyrics
            | ShellAction::OpenMiniPlayer) => self.handle_window_shell_action(a, cx),
            a @ (ShellAction::DspDeck(_)
            | ShellAction::OpenDspSettings
            | ShellAction::HifiOutput(_)
            | ShellAction::SignalSwitch(..)
            | ShellAction::OpenEqualizer) => self.handle_dsp_shell_action(a, cx),
            ShellAction::TriggerPageDock(action_id) => {
                self.handle_appearance_dock_action(&action_id, window, cx)
            }
            ShellAction::ToggleMenu => {
                self.shell.update(cx, |sh, cx| {
                    if sh.model.allows_primary_navigation() {
                        sh.model.menu_open = !sh.model.menu_open;
                        cx.notify();
                    }
                });
            }
            ShellAction::SelectPage(page_id) => {
                if let Some(rest) = page_id.strip_prefix("plugin-title-btn:") {
                    let (plugin_id, button_id) = rest
                        .split_once(':')
                        .map(|(p, b)| (p.to_string(), Some(b.to_string())))
                        .unwrap_or_else(|| (rest.to_string(), None));
                    self.toggle_or_open_experience_flyout(plugin_id, button_id, None, None, cx);
                    return;
                }
                if !self.request_appearance_transition(
                    appearance_controller::AppearanceContinuation::SidebarPage(page_id.clone()),
                    cx,
                ) {
                    return;
                }
                self.history_back.clear();
                self.history_forward.clear();
                self.navigate_to_page(&page_id, cx);
            }
            ShellAction::NavigateBack if self.sdk_collection.is_some() => {
                if self.shared.lock().is_ok_and(|s| s.active_tool.is_some()) {
                    self.open_rhine_console(None, cx);
                } else {
                    push_event(
                        &self.event_queue,
                        AppEvent::SdkCollection(sdk_collection::Command::Exit),
                    );
                }
            }
            ShellAction::NavigateBack => {
                let (playing_open, has_tool) = self
                    .shared
                    .lock()
                    .map(|g| (g.playing_page_open, g.active_tool.is_some()))
                    .unwrap_or((false, false));
                let search_back = self.shared.lock().ok().and_then(|s| {
                    (s.active_page_id == "search")
                        .then(|| crate::search_page::back_action(&s.streaming))
                        .flatten()
                });
                if self.accounts_open() {
                    if !self.provider_accounts.update(cx, |a, cx| a.back(cx)) {
                        self.close_accounts(cx);
                    }
                } else if playing_open {
                    self.set_playing_page_open(false, cx);
                } else if has_tool {
                    self.set_active_tool(None, cx);
                } else if let Some(action) = self.network_back_action() {
                    self.handle_network_action(action, cx);
                } else if (self.shared.lock().is_ok_and(|s| s.imported_id.is_some())
                    && self.external_detail.update(cx, |v, cx| v.back(cx)))
                    || self.artist_profile_back(cx)
                    || self.discovery_pages.update(cx, |v, cx| v.back(cx))
                    || self.provider_library.update(cx, |v, cx| v.back(cx))
                {
                    self.sync_shell_chrome(cx);
                } else if let Some(action) = search_back {
                    self.handle_search_action(&action, cx);
                } else if self.shell.read(cx).model.active_page_id == "genres"
                    && self.local_pages.read(cx).model.active_genre.is_some()
                {
                    self.handle_local_action(
                        LocalPagesAction::SetDetailSection(LibraryDetailSection::GenreBrowse),
                        cx,
                    );
                } else if let Some(prev) = self.history_back.pop() {
                    let current = self.current_history_entry(cx);
                    self.history_forward.push(current);
                    self.visit_history(prev, false, cx);
                }
            }
            ShellAction::NavigateForward => {
                if !self.request_appearance_transition(
                    appearance_controller::AppearanceContinuation::HistoryForward,
                    cx,
                ) {
                    return;
                }
                if let Some(next) = self.history_forward.pop() {
                    let current = self.current_history_entry(cx);
                    self.history_back.push(current);
                    self.visit_history(next, true, cx);
                }
            }
            ShellAction::ToggleGroup(group_id) => {
                self.shell.update(cx, |sh, _| {
                    if let Some(pos) = sh.model.expanded_groups.iter().position(|g| g == &group_id)
                    {
                        sh.model.expanded_groups.remove(pos);
                    } else {
                        sh.model.expanded_groups.push(group_id);
                    }
                });
            }
            ShellAction::OpenImportDialog => {
                self.handle_local_action(
                    LocalPagesAction::Curation(
                        twilight_pages::local_pages::CurationAction::OpenImportDialog,
                    ),
                    cx,
                );
            }
            ShellAction::OpenLogin => {
                self.show_accounts(None, true, cx);
            }
            ShellAction::OpenTool(tool) => {
                let next = if self.shell.read(cx).model.active_tool == Some(tool) {
                    None
                } else {
                    Some(tool)
                };
                if next == Some(TitleBarTool::Dsp)
                    && let Ok(mut g) = self.shared.lock()
                {
                    g.dsp_workspace.active_tab = AudioWorkspaceTab::Overview;
                }
                self.set_active_tool(next, cx);
            }
            ShellAction::ToggleNotifications => self.toggle_task_archive(cx),
            ShellAction::WindowMinimize => window.minimize_window(),
            ShellAction::WindowMaximizeOrRestore => {
                if window.is_fullscreen() || cfg!(target_os = "macos") {
                    window.toggle_fullscreen();
                } else {
                    window.zoom_window();
                }
            }
            ShellAction::WindowClose => {
                if self.is_tour_mode {
                    window.remove_window();
                } else {
                    crate::desktop_session::request(cx, SessionCommand::CloseMain);
                }
            }
            ShellAction::OpenPlayingPage => self.set_playing_page_open(true, cx),
            ShellAction::TogglePlayingPage => {
                let open = !self.shared.lock().is_ok_and(|s| s.playing_page_open);
                self.set_playing_page_open(open, cx)
            }
            ShellAction::OpenPlaybackArtist {
                occurrence,
                name,
                native_id,
            } => self.open_playbar_artist(occurrence, name, native_id, cx),
            ShellAction::ExitPlayingPage => self.set_playing_page_open(false, cx),
            ShellAction::TogglePlayPause => self.toggle_play_pause(cx),
            ShellAction::PreviousTrack => self.step_track(-1, cx),
            ShellAction::NextTrack => self.step_track(1, cx),
            ShellAction::SeekRatio(r) => self.seek_ratio(f64::from(r), cx),
            ShellAction::ToggleFavorite => self.toggle_favorite(cx),
            ShellAction::ToggleOccurrenceFavorite(occurrence) => {
                if let Some(rt) = &self.runtime {
                    let events = self.event_queue.clone();
                    rt.submit_playing_favorite(occurrence, move |result| {
                        if let Err(e) = result {
                            push_event(&events, AppEvent::RuntimeError(e.to_string()))
                        }
                    });
                } else if self.is_tour_mode {
                    self.toggle_favorite(cx);
                }
            }
            ShellAction::CyclePlayMode => self.cycle_play_mode(cx),
            ShellAction::ToggleVolumeDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.volume_drawer_open = !sh.model.volume_drawer_open;
                    if sh.model.volume_drawer_open {
                        sh.model.queue.open = false;
                        sh.model.hifi.open = false;
                    }
                });
            }
            ShellAction::SetVolume(v) => self.set_volume(f64::from(v), cx),
            ShellAction::StepVolume(steps) => {
                let current = self.shell.read(cx).model.playback.volume;
                self.set_volume(
                    f64::from(((current * 100.).round() + steps as f32).clamp(0., 100.)) / 100.,
                    cx,
                );
            }
            ShellAction::SetVolumeUnity => self.set_volume(1.0, cx),
            ShellAction::ToggleMute => self.toggle_user_mute(cx),
            ShellAction::DismissPlaybackDrawers => self.shell.update(cx, |shell, cx| {
                shell.model.volume_drawer_open = false;
                shell.model.queue.open = false;
                shell.model.hifi.open = false;
                cx.notify();
            }),
            ShellAction::ToggleQueueDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = !sh.model.queue.open;
                    if sh.model.queue.open {
                        sh.model.volume_drawer_open = false;
                        sh.model.hifi.open = false;
                    }
                });
            }
            ShellAction::QueuePlayEntry(entry_id) => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::JumpToEntry(entry_id), cx);
                    return;
                }
                if let Some(idx) = self
                    .shell
                    .read(cx)
                    .model
                    .queue
                    .rows
                    .iter()
                    .position(|r| r.queue_entry_id == entry_id)
                {
                    self.activate_track_index(idx, cx);
                }
            }
            ShellAction::QueueRemoveEntry(entry_id) => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::RemoveEntry(entry_id), cx);
                    return;
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows.retain(|r| r.queue_entry_id != entry_id);
                    for (idx, row) in sh.model.queue.rows.iter_mut().enumerate() {
                        row.index = idx;
                    }
                    sh.model.queue.total = sh.model.queue.rows.len();
                    if let Some(cur) = sh.model.queue.current_index {
                        if sh.model.queue.rows.is_empty() {
                            sh.model.queue.current_index = None;
                        } else if cur >= sh.model.queue.rows.len() {
                            sh.model.queue.current_index = Some(sh.model.queue.rows.len() - 1);
                        }
                    }
                });
            }
            ShellAction::QueueAddEntryToPlaylist {
                queue_id,
                revision,
                entry_id,
            } => self.open_queue_playlist(queue_id, revision, entry_id, cx),
            ShellAction::QueueEditEntry {
                queue_id,
                revision,
                entry_id,
                edit,
            } => {
                if self.runtime.is_none()
                    || self.audio_presentation_suspended
                    || self.shell.read(cx).model.queue.busy
                {
                    return;
                }
                let action = match edit {
                    twilight_shell::view_model::QueueRowEdit::Play => {
                        twilight_core::playback::QueueEntryAction::Play
                    }
                    twilight_shell::view_model::QueueRowEdit::Remove => {
                        twilight_core::playback::QueueEntryAction::Remove
                    }
                    twilight_shell::view_model::QueueRowEdit::Duplicate { next } => {
                        twilight_core::playback::QueueEntryAction::Duplicate { next }
                    }
                    twilight_shell::view_model::QueueRowEdit::MoveBefore(id) => {
                        twilight_core::playback::QueueEntryAction::MoveBefore(id)
                    }
                    twilight_shell::view_model::QueueRowEdit::MoveBy(delta) => {
                        twilight_core::playback::QueueEntryAction::MoveBy(delta)
                    }
                };
                self.shell.update(cx, |s, cx| {
                    s.model.queue.busy = true;
                    s.model.queue.error = None;
                    cx.notify();
                });
                self.submit_audio_command(
                    AudioCommand::EditEntry {
                        queue_id,
                        revision: revision as i64,
                        entry_id,
                        action,
                    },
                    cx,
                );
            }
            ShellAction::QueueClear => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::ClearQueue, cx);
                    return;
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows.clear();
                    sh.model.queue.total = 0;
                    sh.model.queue.current_index = None;
                    sh.model.playback.is_playing = false;
                });
            }
            ShellAction::QueueRefresh => {
                if let Some(runtime) = self.runtime.clone() {
                    self.shell
                        .update(cx, |shell, _| shell.model.queue.error = None);
                    if let Some(state) = runtime.app().playback().try_snapshot() {
                        self.project_playback(&runtime, &state, cx);
                    }
                    return;
                }
                let tracks = self.local_pages.read(cx).model.tracks.clone();
                let active_id = self.shell.read(cx).model.playback.track_id.clone();
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows = tracks
                        .iter()
                        .enumerate()
                        .map(|(idx, tr)| QueueRowViewModel {
                            unavailable: false,
                            index: idx,
                            track_id: tr.id.clone(),
                            queue_entry_id: format!("q-{idx}"),
                            title: tr.title.clone(),
                            artist: tr.artist.clone(),
                            cover_url: tr.cover_url.clone(),
                        })
                        .collect();
                    sh.model.queue.total = sh.model.queue.rows.len();
                    sh.model.queue.current_index = active_id
                        .as_deref()
                        .and_then(|aid| sh.model.queue.rows.iter().position(|r| r.track_id == aid));
                    sh.model.queue.revision = sh.model.queue.revision.saturating_add(1);
                });
            }
            ShellAction::QueueLocateCurrent => {
                self.shell.update(cx, |sh, _| {
                    if let Some(idx) = sh.model.queue.current_index {
                        sh.model.queue.selected_entry_id = sh
                            .model
                            .queue
                            .rows
                            .get(idx)
                            .map(|r| r.queue_entry_id.clone());
                    }
                });
            }
            ShellAction::ToggleHifiPanel => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = !sh.model.hifi.open;
                    if sh.model.hifi.open {
                        sh.model.volume_drawer_open = false;
                        sh.model.queue.open = false;
                    }
                });
                self.sync_dsp_deck(cx);
                self.sync_cast_deck_bridge(cx);
                if self.shell.read(cx).model.hifi.open {
                    if self.shell.read(cx).model.hifi.active_tab
                        == twilight_shell::view_model::HifiPanelTab::Output
                    {
                        self.output_deck_action(twilight_shell::hifi_output::Action::Refresh, cx)
                    } else {
                        self.refresh_signal_capabilities(cx)
                    };
                    self.last_telemetry_poll = Instant::now() - Duration::from_millis(501);
                }
            }
            ShellAction::RunPlayerExtension {
                plugin_id,
                contribution_id,
            } => self.run_player_extension(plugin_id, contribution_id, cx),
            ShellAction::OpenPlaybackSettings => {
                self.shell.update(cx, |sh, _| sh.model.hifi.open = false);
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut state) = self.shared.lock() {
                    let s = &mut state.settings_workspace;
                    s.active_section = SettingsSectionKey::Playback;
                    s.active_anchor = None;
                    s.search_query.clear();
                }
            }
            ShellAction::CyclePlaybackRate => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::CycleRate, cx);
                }
            }
            ShellAction::SleepTimer {
                expected,
                selection,
            } => {
                if let Some(runtime) = self.runtime.clone() {
                    let settings = runtime.app().settings().snapshot();
                    match runtime.app().playback().edit_desktop_sleep_timer(
                        expected.as_ref(),
                        selection,
                        &settings,
                    ) {
                        Ok(state) => self.project_playback(&runtime, &state, cx),
                        Err(e) => self.report_error(format!("睡眠定时器设置失败：{e}"), cx),
                    }
                }
            }
            ShellAction::SelectHifiTab(tab) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.active_tab = tab;
                });
                self.sync_dsp_deck(cx);
                self.sync_cast_deck_bridge(cx);
                if tab == twilight_shell::view_model::HifiPanelTab::Output {
                    self.output_deck_action(twilight_shell::hifi_output::Action::Refresh, cx);
                }
            }
            ShellAction::ResizeHifiPanel(w) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.width_px = w; // already constrained against the actual viewport during drag
                });
            }
            ShellAction::TogglePluginFlyout(target) => {
                let (plugin_id, experience_id) = target
                    .split_once(':')
                    .map(|(p, e)| (p.to_string(), Some(e.to_string())))
                    .unwrap_or_else(|| (target, None));
                self.toggle_or_open_experience_flyout(plugin_id, None, experience_id, None, cx);
            }
        }
    }
}
