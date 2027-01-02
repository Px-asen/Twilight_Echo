use super::*;

#[derive(Debug, Clone)]
pub enum Event {}

#[derive(Default)]
pub(crate) struct DomainState {}

#[derive(Default, Clone)]
pub(crate) struct CompanionWindows {
    pub mini: Option<WindowHandle<MiniPlayerWindow>>,
    pub lyrics: Option<WindowHandle<DesktopLyricsWindow>>,
    pub island: Option<WindowHandle<DynamicIslandWindow>>,
}
impl CompanionWindows {
    pub fn close(&mut self, cx: &mut App) {
        if let Some(handle) = self.mini.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        if let Some(handle) = self.lyrics.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        if let Some(handle) = self.island.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
    pub fn sync(&self, runtime: &TwilightRuntime, cx: &mut App) {
        if self.mini.is_none() && self.island.is_none() && self.lyrics.is_none() {
            return;
        }
        let Some(playback) = runtime.app().playback().try_shared_snapshot() else {
            return;
        };
        let now = now_epoch_ms().max(0) as u64;
        let snap = (self.mini.is_some() || self.island.is_some())
            .then(|| mini_snapshot_from_state(runtime, &playback, now));
        if let (Some(handle), Some(snap)) = (self.mini, snap.as_ref()) {
            let _ = handle.update(cx, |view, _, cx| {
                let motion_changed = view.set_motion_preference(runtime.app().settings().snapshot().motion_preference, reduced_motion());
                if view.state.needs_repaint(snap) {
                    view.set_state(snap.clone(), now);
                    cx.notify();
                } else if motion_changed {
                    cx.notify();
                }
            });
        }
        if let (Some(handle), Some(snap)) = (self.island, snap) {
            let _ = handle.update(cx, |view, _, cx| {
                if view.state.needs_repaint(&snap) {
                    view.set_state(snap, now);
                    cx.notify();
                }
            });
        }
        if let Some(handle) = self.lyrics {
            let _ = handle.update(cx, |view, _, cx| {
                if view.push_clock(crate::desktop_lyrics_preferences::clock(&playback.clock, now)) {
                    cx.notify();
                }
            });
        }
    }
}

pub(crate) fn live_mini_snapshot(runtime: &TwilightRuntime) -> MiniPlayerStateSnapshot {
    mini_snapshot_from_state(
        runtime,
        &runtime.app().playback().snapshot(),
        now_epoch_ms().max(0) as u64,
    )
}
pub(crate) fn try_live_mini_snapshot(runtime: &TwilightRuntime) -> Option<MiniPlayerStateSnapshot> {
    let playback = runtime.app().playback().try_shared_snapshot()?;
    Some(mini_snapshot_from_state(runtime, &playback, now_epoch_ms().max(0) as u64))
}

pub(crate) fn mini_snapshot_from_state(
    runtime: &TwilightRuntime,
    playback: &twilight_core::playback::PlaybackCoordinatorState,
    now: u64,
) -> MiniPlayerStateSnapshot {
    let playing = playback.clock.state == PlaybackTransportState::Playing;
    let entry = playback
        .window
        .as_ref()
        .and_then(|window| window.current.as_ref());
    // Local files can have a complete decoder probe before their catalog row has been enriched.
    let audio = entry.and_then(|entry| runtime.app().playback()
        .observed_native_playback_info(Some(&entry.entry_id)));
    let favorite=runtime.observe_favorite(entry);
    let snapshot = entry.and_then(|e| {
        e.snapshot_json
            .as_deref()
            .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
    });
    let is_live = entry.is_some_and(|e| {
        compact_bar_controller::live_stream(
            &e.track_id,
            e.track.is_some(),
            snapshot.as_ref(),
            playback.clock.duration,
        )
    });
    let duration = if playback.clock.duration.is_finite() && playback.clock.duration > 0.0 {
        playback.clock.duration
    } else {
        entry.map_or(0.0, twilight_core::playback::entry_duration_seconds)
    };
    MiniPlayerStateSnapshot {
        captured_at_ms: Some(now),
        is_playing: playing,
        is_loading: playback.clock.state == PlaybackTransportState::Loading,
        is_live,
        current_time: playback.clock.position,
        duration,
        playback_rate: playback.clock.rate,
        locale: runtime.app().settings().resolved_locale(),
        volume: playback.volume,
        favorite_liked: favorite.liked,
        play_mode: match playback.play_mode {
            PlaybackOrderMode::Sequential => MiniPlayerPlayMode::Sequential,
            PlaybackOrderMode::ListLoop => MiniPlayerPlayMode::ListLoop,
            PlaybackOrderMode::Repeat => MiniPlayerPlayMode::Repeat,
            PlaybackOrderMode::Shuffle => MiniPlayerPlayMode::Shuffle,
            PlaybackOrderMode::Heart => MiniPlayerPlayMode::Heart,
        },
        favorite_available: favorite.available,
        queue_index: playback
            .window
            .as_ref()
            .and_then(|w| isize::try_from(w.queue.index).ok())
            .unwrap_or(-1),
        queue_length: playback.window.as_ref().map_or(0, |w| w.queue.total),
        track: entry.map(|entry| {
            let track = entry.track.as_ref();
            let tag = |k: &str| snapshot.as_ref()?.get(k)?.as_u64();
            let text = |k: &str| snapshot.as_ref()?.get(k)?.as_str();
            twilight_windows::common::MiniPlayerTrackSnapshot {
                id: entry.track_id.clone(),
                title: track
                    .map(|t| t.title.clone())
                    .or_else(|| text("title").map(str::to_owned))
                    .unwrap_or_default(),
                artist: track.map(|t| t.artist.clone())
                    .or_else(|| text("artist").map(str::to_owned)).unwrap_or_default(),
                album: track.map(|t| t.album.clone())
                    .or_else(|| text("album").map(str::to_owned)).unwrap_or_default(),
                album_artist: track.map(|t| t.album_artist.clone())
                    .or_else(|| text("albumArtist").map(str::to_owned)).unwrap_or_default(),
                cover: CoverResolver::new(runtime).playback_cover(track,snapshot.as_ref(),twilight_core::ArtworkSize::Grid),
                track_number: track
                    .and_then(|t| t.track_number)
                    .and_then(|n| u32::try_from(n).ok())
                    .or_else(|| u32::try_from(tag("trackNumber")?).ok())
                    .unwrap_or(0),
                format: track
                    .map(|t| t.codec.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| text("format"))
                    .or_else(|| {
                        audio
                            .as_ref()
                            .map(|a| a.codec.as_str())
                            .filter(|s| !s.is_empty())
                    })
                    .map(str::to_owned),
                sample_rate: audio
                    .as_ref()
                    .map(|a| a.source_sample_rate)
                    .filter(|n| *n > 0)
                    .or_else(|| {
                        track
                            .and_then(|t| t.sample_rate)
                            .and_then(|n| u32::try_from(n).ok())
                    })
                    .or_else(|| u32::try_from(tag("sampleRate")?).ok()),
                bit_depth: audio
                    .as_ref()
                    .and_then(|a| u8::try_from(a.source_bit_depth).ok())
                    .filter(|n| *n > 0)
                    .or_else(|| {
                        track
                            .and_then(|t| t.bits_per_sample)
                            .and_then(|n| u8::try_from(n).ok())
                    })
                    .or_else(|| u8::try_from(tag("bitDepth")?).ok()),
                cover_source: None,
            }
        }),
        ..Default::default()
    }
    .normalized()
}

impl TwilightDesktopApp {
    pub(super) fn tick_window_domain(&mut self) {
        let _ = &self.window_domain;
    }

    pub(super) fn handle_window_domain_event(
        &mut self,
        event: Event,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        match event {}
    }

    pub(crate) fn presentation_checkpoint(
        &self,
        window: &Window,
        cx: &App,
    ) -> PresentationCheckpoint {
        let bounds = match window.window_bounds() {
            WindowBounds::Windowed(bounds)
            | WindowBounds::Maximized(bounds)
            | WindowBounds::Fullscreen(bounds) => bounds,
        };
        let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        PresentationCheckpoint {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            page: shared.active_page_id.clone(),
            tool: shared.active_tool,
            section: shared.settings_workspace.active_section,
            menu_open: self.shell.read(cx).model.menu_open,
            mini: self.mini_player_win.is_some(),
            lyrics: self.desktop_lyrics_win.is_some(),
            maximized: window.is_maximized(),
            fullscreen:window.is_fullscreen(),
        }
    }

    pub(crate) fn take_companions(&mut self) -> CompanionWindows {
        CompanionWindows {
            mini: self.mini_player_win.take(),
            lyrics: self.desktop_lyrics_win.take(),
            island: self.dynamic_island_win.take(),
        }
    }
    pub(crate) fn adopt_companions(&mut self, companions: CompanionWindows,cx:&mut Context<Self>) {
        self.mini_player_win = companions.mini;
        self.desktop_lyrics_win = companions.lyrics.filter(|h|h.entity(cx).is_ok());
        self.show_lyric_indicator(self.desktop_lyrics_win.is_some(),cx);
        self.dynamic_island_win = companions.island;
    }

    pub(crate) fn unload_presentation(&mut self, cx: &mut Context<Self>) -> Vec<tokio::task::JoinHandle<()>> {
        self.close_all_companion_windows(cx);
        self.suspend_audio_presentation()
    }

    pub(crate) fn restore_presentation(
        &mut self,
        checkpoint: PresentationCheckpoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_to_page(&checkpoint.page, cx);
        self.set_active_tool(checkpoint.tool, cx);
        self.shell
            .update(cx, |shell, _| shell.model.menu_open = checkpoint.menu_open);
        if let Ok(mut state) = self.shared.lock() {
            state.settings_workspace.active_section = checkpoint.section;
        }
        super::saved_main_window::restore_mode(window,checkpoint.maximized,checkpoint.fullscreen);
        if checkpoint.mini {
            self.open_or_focus_mini_player(cx);
        }
        let lyrics_enabled = self.runtime.as_ref().map_or(checkpoint.lyrics, |rt| {
            rt.app().settings().snapshot().desktop_lyrics.as_ref().is_some_and(|s|s["enabled"]==true)
        });
        if lyrics_enabled {
            self.open_or_focus_desktop_lyrics(cx);
        } else {
            self.close_desktop_lyrics(cx);
        }
        if let Some(runtime) = self.runtime.clone() {
            self.refresh_playback(&runtime, cx);
        }
    }

    pub(crate) fn show_mini_player(&mut self, cx: &mut Context<Self>) -> bool {
        self.open_or_focus_mini_player(cx);
        self.mini_player_win.is_some()
    }

    pub(super) fn sync_queue_workspace(&mut self, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::QueueWorkspace) {
            return;
        }
        let queue = self.shell.read(cx).model.queue.clone();
        let runtime = self.runtime.clone();
        self.dialogs_host.update(cx, |host, _| {
            let model = &mut host.model.queue_workspace;
            model.queue_id = queue.queue_id;
            model.revision = queue.revision;
            model.total = queue.total;
            model.can_undo = queue.can_undo;
            model.undo_label = queue.undo_label;
            model.busy = queue.busy;
            model.error = queue.error;
            if let Some(runtime) = runtime {
                match runtime
                    .app()
                    .playback()
                    .workspace_revision()
                    .and_then(|revision| {
                        if model
                            .snapshot
                            .as_ref()
                            .is_some_and(|snapshot| snapshot.revision == revision)
                        {
                            Ok(None)
                        } else {
                            runtime.app().playback().workspace_snapshot().map(Some)
                        }
                    }) {
                    Ok(Some(snapshot)) => model.snapshot = Some(snapshot),
                    Ok(None) => {}
                    Err(error) => model.error = Some(error.to_string()),
                }
            }
        });
    }

    fn open_queue_workspace(&mut self, history: bool, cx:&mut Context<Self>) {
        self.dialogs_host.update(cx, |host,cx| {
            // The Vue dialog is remounted each time. Keep only the read-through
            // snapshot cache; a previous selection or delete prompt is not a draft.
            let snapshot=host.model.queue_workspace.snapshot.take();
            host.model.queue_workspace=twilight_pages::queue_workspace::QueueWorkspaceModel {
                history_tab:history, snapshot, ..Default::default()
            };
            host.model.active_dialog=Some(DialogKind::QueueWorkspace);
            cx.notify();
        });
        self.sync_queue_workspace(cx);
    }

    pub(super) fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::CommandPalette) {
            return;
        }
        let shell = &self.shell.read(cx).model;
        let locale = shell.locale;
        let context = CommandPaletteContext {
            has_current_track: shell.playback.track_id.is_some(),
            current_track_title: shell
                .playback
                .track_id
                .as_ref()
                .map(|_| shell.playback.title.clone()),
            playing: shell.playback.is_playing,
            loading: shell.playback.is_buffering,
            lyrics_visible: self.desktop_lyrics_win.is_some(),
            queue_len: shell.queue.total,
            can_undo_queue: shell.queue.can_undo,
            undo_label: shell.queue.undo_label.clone(),
            translator: Some(twilight_core::Translator::new(shell.locale)),
        };
        self.dialogs_host.update(cx, |host, cx| {
            let old = host.model.command_palette.rows.clone();
            host.model.command_palette.navigation =
                twilight_pages::command_palette::navigation_actions_for(
                    &twilight_core::builtin_navigation_pages_for(locale),
                    twilight_ui::ActiveLocaleState::current(cx),
                );
            let selected = host.model.command_palette.selected;
            twilight_pages::command_palette::rebuild(
                &mut host.model.command_palette,
                &context,
                &host.model.command_query,
            );
            if old != host.model.command_palette.rows
                || selected != host.model.command_palette.selected
            {
                cx.notify();
            }
        });
    }

    fn load_palette_playlists(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else { return; };
        self.palette_playlists_request += 1;
        let request = self.palette_playlists_request;
        let events = self.event_queue.clone();
        let db = runtime.app().db().clone();
        let locale = runtime.app().resolved_locale();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || crate::command_palette::local_playlists_for(&db, locale))
                .await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
            push_event(&events, AppEvent::PalettePlaylistsFinished(request, result));
        }).detach();
    }

    pub(super) fn search_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_song_page = None;
        if let Some(cancel) = self.palette_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.palette_request += 1;
        let request = self.palette_request;
        let query = self.dialogs_host.read(cx).model.command_query.clone();
        let offset = self.dialogs_host.read(cx).model.command_palette.offset;
        let composing = self.dialogs_host.read(cx).model.command_palette.composing;
        let should_search = !composing && !query.trim().is_empty() && !query.trim_start().starts_with('>');
        self.dialogs_host.update(cx, |host, cx| {
            let m = &mut host.model.command_palette;
            m.media.clear();
            m.error = None;
            m.provider_errors.clear();
            m.failed = None;
            m.has_more = false;
            m.media_has_more = false;
            m.loading = should_search && self.runtime.is_some();
            host.command_scroll
                .scroll_to_item(0, gpui::ScrollStrategy::Top);
            cx.notify();
        });
        self.refresh_palette(cx);
        if !should_search {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.palette_cancel = Some(cancel.clone());
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            let result =
                crate::command_palette::search_songs_runtime(runtime, query, offset, cancel.clone())
                    .await
                    .map_err(|e| e.to_string());
            if !cancel.load(std::sync::atomic::Ordering::Acquire) {
                push_event(&events, AppEvent::PaletteSearchFinished(request, result));
            }
        })
        .detach();
    }

    pub(super) fn execute_palette(&mut self, id: &str, cx: &mut Context<Self>) {
        use twilight_pages::command_palette::Target;
        if self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::CommandPalette) {
            return;
        }
        self.refresh_palette(cx);
        let model = &self.dialogs_host.read(cx).model.command_palette;
        if model.busy || model.composing {
            return;
        }
        let Some(row) = model
            .rows
            .iter()
            .find(|row| row.id == id && row.disabled.is_none())
            .cloned()
        else {
            return;
        };
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if let Target::Song(source_key) = &row.target {
            let Some(page) = self.palette_song_page.clone() else {
                return;
            };
            let source_key = source_key.clone();
            if let Some(cancel) = self.palette_cancel.take() {
                cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            self.palette_cancel = Some(cancel.clone());
            self.palette_request += 1;
            let request = self.palette_request;
            self.dialogs_host.update(cx, |host, cx| {
                let m = &mut host.model.command_palette;
                m.busy = true;
                m.loading = false;
                m.error = None;
                m.failed = Some(id.into());
                cx.notify();
            });
            let events = self.event_queue.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                let result = runtime
                    .play_search_result(page, &source_key, cancel)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                push_event(&events, AppEvent::PaletteCommandFinished(request, result));
            })
            .detach();
            return;
        }
        if matches!(
            row.target,
            Target::TogglePlay | Target::UndoQueue | Target::ClearQueue | Target::Track(_)
        ) {
            if let Some(cancel) = self.palette_cancel.take() {
                cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            self.palette_request += 1;
            let request = self.palette_request;
            let queue = self.shell.read(cx).model.queue.clone();
            self.dialogs_host.update(cx, |host, cx| {
                let m = &mut host.model.command_palette;
                m.busy = true;
                m.loading = false;
                m.error = None;
                m.failed = Some(id.into());
                cx.notify();
            });
            let events = self.event_queue.clone();
            gpui_tokio::Tokio::spawn(cx,async move{
                let result=tokio::task::spawn_blocking(move||->twilight_core::CoreResult<()>{
                    let pb=runtime.app().playback();
                    match row.target {
                        Target::TogglePlay=>{if pb.snapshot().clock.state==PlaybackTransportState::Playing{pb.pause()?;}else{if pb.native().is_none(){return Err(twilight_core::CoreError::NotFound("音频引擎不可用".into()));}pb.play()?;}},
                        Target::UndoQueue=>{pb.undo_queue(&queue.queue_id,queue.revision as i64)?;},
                        Target::ClearQueue=>{pb.clear_queue_fenced(&queue.queue_id,queue.revision as i64)?;},
                        Target::Track(track)=>{
                            if pb.native().is_none(){return Err(twilight_core::CoreError::NotFound("音频引擎不可用".into()));}
                            let q=twilight_core::twilight_db::queue::create_library_queue_fenced(runtime.app().db(),None,&[twilight_core::twilight_db::queue::QueueInsertItem{track_id:track.id.clone(),snapshot_json:None}],twilight_core::twilight_db::queue::QueueOrder::Original,Some(twilight_core::twilight_db::queue::QueuePlayMode::Sequential),Some(0),"palette",None,std::slice::from_ref(&track))?;
                            pb.bind_queue(&q.id,PlaybackOrderMode::Sequential,true,0.)?;
                        },_=>unreachable!(),
                    }Ok(())
                }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                push_event(&events,AppEvent::PaletteCommandFinished(request,result));
            }).detach();
            return;
        }
        self.dialogs_host
            .update(cx, |host, _| host.model.active_dialog = None);
        match row.target {
            Target::Sessions | Target::SaveSession | Target::History => {
                self.open_queue_workspace(matches!(row.target, Target::History), cx);
            }
            Target::Zones => self.set_active_tool(Some(TitleBarTool::Zones), cx),
            Target::NowPlaying => self.set_playing_page_open(true, cx),
            Target::Equalizer | Target::Dsp => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut state) = self.shared.lock() {
                    state.dsp_workspace.active_tab = if matches!(row.target, Target::Equalizer) {
                        AudioWorkspaceTab::Equalizer
                    } else {
                        AudioWorkspaceTab::Overview
                    };
                }
            }
            Target::Lyrics => self.change_boolean_setting("desktopLyrics", true, cx),
            Target::Settings { section, anchor } => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                push_event(&self.event_queue, AppEvent::SettingsTarget(section, anchor));
            }
            Target::Playlist(id) => {
                self.navigate_to_page("playlists", cx);
                self.handle_local_action(LocalPagesAction::OpenPlaylist(id), cx);
            }
            Target::Page(id) => self.navigate_to_page(&id, cx),
            _ => {}
        }
    }

    pub(super) fn start_workspace_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let model = self.dialogs_host.read(cx).model.queue_workspace.clone();
        if model.pending || model.busy {
            return;
        }
        if matches!(action, DialogsAction::WorkspaceSave(false))
            && !twilight_pages::queue_workspace::can_save_new_session(
                model.total,
                model.restoring,
                &model.name,
            )
        {
            return;
        }
        let expected = model.snapshot.as_ref().map_or(0, |s| s.revision);
        let selected = model.selected.clone();
        let name = model.name.clone();
        let restoring = matches!(action, DialogsAction::WorkspaceRestore(_));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.workspace_request += 1;
        let request = self.workspace_request;
        self.workspace_cancel = Some(cancel.clone());
        self.dialogs_host.update(cx, |host, cx| {
            let model = &mut host.model.queue_workspace;
            model.pending = true;
            model.restoring = restoring;
            model.operation_error = None;
            model.message.clear();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx,async move{
            let result=async {
                let mut sources=twilight_core::playback::WorkspaceRestoreSources::default();
                if restoring {
                    let requested=model.snapshot.as_ref().and_then(|s|s.data.sessions.iter().find(|s|Some(&s.id)==selected.as_ref()));
                    let kinds=requested.map(|s|s.entries.iter().filter_map(|e|e["source"].as_str()).collect::<std::collections::HashSet<_>>()).unwrap_or_default();
                    if kinds.contains("network"){
                        sources.network_profiles=runtime.network_sources().list_profiles().await.map_err(|e|e.to_string())?.into_iter().map(|p|p.id).collect();
                    }
                    if kinds.contains("radio"){
                        for station in runtime.radio().list_stations().await.map_err(|e|e.to_string())?{
                            sources.streams.insert(format!("radio:{}",station.id),serde_json::json!({"id":station.id,"source":"radio","title":station.name,"artist":"网络电台","album":"Radio","duration":0.,"streamUrl":station.url}));
                        }
                    }
                    if kinds.contains("podcast"){
                        for sub in runtime.podcasts().list_subscriptions().await.map_err(|e|e.to_string())?{
                            for episode in sub.episodes{
                                let id=format!("podcast:{}:{}",sub.id,episode.guid);
                                sources.streams.insert(format!("podcast:{id}"),serde_json::json!({"id":id,"source":"podcast","title":episode.title,"artist":sub.author.as_ref().unwrap_or(&sub.title),"album":sub.title,"duration":episode.duration_secs.unwrap_or(0),"streamUrl":episode.audio_url}));
                            }
                        }
                    }
                    if kinds.iter().any(|k|!matches!(*k,"local"|"radio"|"podcast"|"network")){
                        let enabled=runtime.plugin_manager().list_descriptors().await.into_iter().filter(|d|d.enabled&&d.error.is_none()).map(|d|d.manifest.id).collect::<std::collections::HashSet<_>>();
                        sources.providers=runtime.plugin_manager().list_registered_providers().await.into_iter()
                            .filter(|p|enabled.contains(&p.plugin_id)&&p.capabilities.contains(&twilight_core::twilight_plugins::types::TwilightMediaProviderCapability::PlaybackUrl)&&p.health.as_ref().is_none_or(|h|h["available"]!=false))
                            .map(|p|p.id).collect();
                    }
                }
                tokio::task::spawn_blocking(move || -> Result<_,String>{
                    use twilight_core::twilight_db::queue_workspace::Edit;
                    let pb=runtime.app().playback();
                    let mut restored=None;
                    let (snapshot,message)=match action {
                        DialogsAction::WorkspaceSave(overwrite)=>{
                            let id=if overwrite{Some(selected.clone().ok_or("请选择会话")?)}else{None};
                            let name=if overwrite{model.snapshot.as_ref().and_then(|s|s.data.sessions.iter().find(|s|Some(&s.id)==selected.as_ref())).ok_or("会话已删除")?.name.clone()}else{name};
                            (pb.save_workspace_session(expected,name,id).map_err(|e|e.to_string())?,if overwrite{"已用当前队列覆盖会话"}else{"会话已保存"})
                        },
                        DialogsAction::WorkspaceRename=>(pb.edit_workspace(expected,Edit::Rename{id:selected.ok_or("请选择会话")?,name}).map_err(|e|e.to_string())?,"会话已重命名"),
                        DialogsAction::WorkspaceDelete=>{
                            if !model.deleting{return Err("请先确认删除会话".into());}
                            (pb.edit_workspace(expected,Edit::Remove{id:selected.ok_or("请选择会话")?}).map_err(|e|e.to_string())?,"会话已删除")
                        },
                        DialogsAction::WorkspaceRestore(play)=>{
                            restored=Some(pb.restore_workspace_session(expected,&selected.ok_or("请选择会话")?,play,&cancel,&sources).map_err(|e|e.to_string())?);
                            (pb.workspace_snapshot().map_err(|e|e.to_string())?,if play{"已恢复会话并请求播放"}else{"已恢复会话，等待播放"})
                        },
                        DialogsAction::WorkspaceReload=>(pb.reload_workspace().map_err(|e|e.to_string())?,"已重新读取会话，请重试操作"),
                        _=>return Err("不支持的会话操作".into()),
                    };
                    Ok((snapshot,restored,message.to_owned()))
                }).await.map_err(|e|e.to_string())?
            }.await;
            push_event(&queue,AppEvent::WorkspaceFinished{request,result});
        }).detach();
    }

    pub(super) fn sync_live_lyrics(&mut self,entry:Option<&twilight_core::twilight_db::queue::QueueEntryView>,cx:&mut Context<Self>){
        use twilight_pages::playing_music::stage::LyricReadState as Status;
        // Dropping a gpui_tokio Task aborts its Tokio future, including a sleeping retry.
        self.lyric_read_task.take();
        let token=self.playing_lyrics.begin(entry.map(|e|e.entry_id.as_str()));
        let Some((entry,rt))=entry.cloned().zip(self.runtime.clone())else{self.publish_live_lyrics(None,None,Status::Ready,cx);return};
        let id=entry.track_id.clone();self.publish_live_lyrics(Some(&id),None,Status::Loading,cx);
        let queue=self.event_queue.clone();
        self.lyric_read_task=Some(gpui_tokio::Tokio::spawn(cx,async move{
            for n in 0..=crate::playing_lyrics::RETRY_MS.len(){
                if n>0{
                    tokio::time::sleep(std::time::Duration::from_millis(crate::playing_lyrics::RETRY_MS[n-1])).await;
                    push_event(&queue,AppEvent::PlayingLyricsLoading(token,id.clone(),n));
                }
                let result=rt.resolve_playing_occurrence(entry.clone()).await.map(Box::new);
                let retry=result.as_ref().is_ok_and(|s|s.failed_source.is_some());
                push_event(&queue,AppEvent::PlayingLyricsReady(token,id.clone(),n,result));
                if !retry{break;}
            }
        }));
    }
    pub(super) fn publish_live_lyrics(&mut self,track_id:Option<&str>,resolved:Option<&twilight_core::ResolvedTrackLyricsSession>,status:twilight_pages::playing_music::stage::LyricReadState,cx:&mut Context<Self>){
        let pb=&self.shell.read(cx).model.playback;
        let info=serde_json::json!({"id":track_id,"title":pb.title,"artist":pb.artist,"album":pb.album,"duration":pb.duration_sec});
        self.lyric_deck.update(cx,|d,cx|d.project(info,resolved,matches!(status,twilight_pages::playing_music::stage::LyricReadState::Loading),cx));
        let desktop_status=match (&status,track_id, resolved){
            (_,None,_)=>twilight_windows::desktop_lyrics::DesktopLyricsStatus::Idle,
            (twilight_pages::playing_music::stage::LyricReadState::Loading,_,_)=>twilight_windows::desktop_lyrics::DesktopLyricsStatus::Loading,
            (twilight_pages::playing_music::stage::LyricReadState::Failed(_),_,_)=>twilight_windows::desktop_lyrics::DesktopLyricsStatus::Error,
            (_,_,Some(s)) if !s.lines.is_empty()=>twilight_windows::desktop_lyrics::DesktopLyricsStatus::Ready,
            _=>twilight_windows::desktop_lyrics::DesktopLyricsStatus::Empty,
        };
        let display=self.runtime.as_ref().map(|r|r.app().lyrics().display_preferences()).unwrap_or((true,false));
        let lines = resolved
            .as_ref()
            .map(|session| session.lines.as_slice())
            .unwrap_or_default();
        self.playing_music.update(cx, |page,cx| {
            page.stage.lyrics=status;page.stage.is_ttml=resolved.is_some_and(|r|r.is_ttml);
            let model=&mut page.model;
            model.lyric_offset_seconds=resolved.map_or(0.,|s|s.effective_offset_seconds);
            model.show_translation=display.0;
            model.show_romanization=display.1;
            model.lines=lines.iter().enumerate().map(crate::playing_lyrics::project_playing_line).collect();
            page.lyrics_changed();cx.notify();
        });
        let playback = &self.shell.read(cx).model.playback;
        let session = &mut self.seed_bundle.desktop_lyrics_session;
        session.content_revision = session.content_revision.saturating_add(1);
        session.session_id = format!(
            "{}:{}",
            track_id.unwrap_or_default(),
            session.content_revision
        );
        session.track =
            track_id.map(
                |id| twilight_windows::desktop_lyrics::DesktopLyricsTrackSummary {
                    id: id.into(),
                    title: playback.title.clone(),
                    artist: playback.artist.clone(),
                },
            );
        session.status = desktop_status;
        session.lyric_offset_ms = resolved.as_ref().map_or(0, |session| {
            (session.effective_offset_seconds * 1000.0).round() as i64
        });
        session.lines = lines
            .iter()
            .enumerate()
            .map(crate::playing_lyrics::project_desktop_line)
            .collect();
        if let Some(handle) = &self.desktop_lyrics_win {
            let session = session.clone();
            let _ = handle.update(cx, |window, _, cx| {
                window.set_session(session);
                cx.notify();
            });
        }
        self.seed_bundle.dynamic_island_lyrics.track_id = track_id.map(str::to_string);
        self.seed_bundle.dynamic_island_lyrics.lines = lines
            .iter()
            .map(|line| DynamicIslandLyricLine {
                time: line.time,
                original: line.text.clone(),
                translation: line.translation.clone(),
                romanization: line.romanization.clone(),
            })
            .collect();
        if let Some(handle) = &self.dynamic_island_win {
            let lyrics = self.seed_bundle.dynamic_island_lyrics.clone();
            let _ = handle.update(cx, |window, _, cx| {
                window.lyrics = lyrics;
                cx.notify();
            });
        }
    }

    pub(super) fn open_current_credit(&mut self,artist:Option<&str>,cx:&mut Context<Self>){
        let Some(rt)=&self.runtime else{return};
        let state=rt.app().playback().snapshot();let Some(row)=state.window.as_ref().and_then(|w|w.current.as_ref()).and_then(|e|e.track.as_ref())else{return};
        use twilight_core::twilight_db::{collection_search::Kind,search::normalize_search_text};
        let target=if let Some(name)=artist{LocalDetailTarget{kind:Kind::Artists,id:format!("artist:{}",normalize_search_text(name))}}
            else{LocalDetailTarget{kind:Kind::Albums,id:row.album_key.clone()}};
        let prev=self.current_history_entry(cx);
        match self.enter_search_library_detail(target,None,false,cx){
          Ok(())=>{self.set_playing_page_open(false,cx);self.history_back.push(prev);self.history_forward.clear();self.sync_shell_chrome(cx);}
          Err(e)=>self.report_error(e.to_string(),cx)
        }
    }
    pub(super) fn close_lyric_editor(&mut self,cx:&mut Context<Self>){
        if let Some(editor)=&self.lyric_editor && !editor.update(cx,|e,cx|{let ok=e.save();cx.notify();ok}){return}
        self.lyric_editor=None;self.refresh_settings_projection();self.shell.update(cx,|sh,cx|{sh.hifi_hidden_for_lyrics=false;cx.notify()});self.playing_music.update(cx,|p,cx|{p.model.customizer_open=false;cx.notify();});self.sync_shell_chrome(cx);cx.notify();
    }

    pub(super) fn set_playing_layout(&mut self, layout: twilight_core::NowPlayingLayout, cx: &mut Context<Self>) {
        if let Some(rt) = &self.runtime
            && let Err(e) = rt.app().update_settings(|s| s.now_playing_layout = layout)
        {
            return self.report_error(e.to_string(), cx);
        }
        self.playing_music.update(cx, |p, cx| {
            p.stage.layout = layout;
            p.model.visualizer_open = false;
            p.stop_instrument();
            p.dismiss_stage_menu();
            cx.notify();
        });
        self.refresh_settings_projection();
        self.sync_shell_chrome(cx);
        cx.notify();
    }

    pub(super) fn handle_playing_action(&mut self, action: PlayingMusicAction, cx: &mut Context<Self>) {
        if self.playing_music.read(cx).model.visualizer_open && matches!(&action,PlayingMusicAction::TogglePlayPause|PlayingMusicAction::PreviousTrack|PlayingMusicAction::NextTrack|PlayingMusicAction::SeekSeconds(_)){
            self.playing_music.update(cx,|p,_|p.instrument_control());
        }
        match action {
            PlayingMusicAction::OpenArtist(name)=>self.open_current_credit(Some(&name),cx),
            PlayingMusicAction::OpenAlbum=>self.open_current_credit(None,cx),
            PlayingMusicAction::OpenSourcePlaylist => {
                let Some((provider, id)) = self.playing_music.read(cx).stage.playlist_origin.clone() else {
                    return;
                };
                self.set_playing_page_open(false, cx);
                self.navigate_with_origin("library", true, Some((provider, id)), cx);
            }
            PlayingMusicAction::Close => self.set_playing_page_open(false, cx),
            PlayingMusicAction::OpenPlayerAppearance=>self.set_active_tool(Some(TitleBarTool::Appearance),cx),
            PlayingMusicAction::TogglePlayPause => self.toggle_play_pause(cx),
            PlayingMusicAction::PreviousTrack => self.step_track(-1, cx),
            PlayingMusicAction::NextTrack => self.step_track(1, cx),
            PlayingMusicAction::SeekSeconds(sec) => {
                let dur = self.playing_music.read(cx).model.duration_sec.max(1.0);
                self.seek_ratio((sec / dur).clamp(0.0, 1.0), cx);
            }
            PlayingMusicAction::ToggleVisualizer => {
                self.playing_music.update(cx, |pm, _| {
                    pm.model.visualizer_open = !pm.model.visualizer_open;
                    pm.stop_instrument();
                });
                self.sync_shell_chrome(cx);
            }
            PlayingMusicAction::SetVisualizerMode(mode) => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.visualizer.mode = mode;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::ToggleCustomizer => {
                if self.lyric_editor.is_some(){self.close_lyric_editor(cx)}else{
                    if let Err(e)=self.flush_lyrics_settings(cx){self.report_error(e.to_string(),cx);return;}
                    let queue=self.event_queue.clone();let page=self.playing_music.clone();let rt=self.runtime.clone();
                    self.lyric_editor=Some(cx.new(|cx|crate::lyric_editor::Editor::new(page,rt,Arc::new(move|s|push_event(&queue,AppEvent::LyricEditor(s))),cx)));
                    self.playing_music.update(cx,|p,_|{p.model.customizer_open=true;p.lyric_hint.pending=false;});
                    self.sync_shell_chrome(cx);
                    cx.notify();
                }
            }
            PlayingMusicAction::DismissLyricHint => {
                if let Some(rt)=&self.runtime{crate::lyric_editor::mark_intro_seen(rt);}
                self.playing_music.update(cx,|p,cx|{p.lyric_hint.pending=false;cx.notify();});
            }
            PlayingMusicAction::UpdateAppearance(mut appearance) => {
                appearance.normalize();
                if let Some(rt)=&self.runtime{
                    let value=match serde_json::to_value(&appearance){Ok(v)=>v,Err(e)=>{self.report_error(e.to_string(),cx);return}};
                    if let Err(e)=rt.app().update_settings(|s|s.lyrics_appearance=Some(value)){
                        self.report_error(e.to_string(),cx);return;
                    }
                }
                self.playing_music.update(cx,|p,cx|{p.set_lyric_appearance(appearance);cx.notify();});
            }
            action @ (PlayingMusicAction::SetMvMode(_) | PlayingMusicAction::ToggleMovieEnabled | PlayingMusicAction::CycleMovieSource | PlayingMusicAction::CycleMovieQuality | PlayingMusicAction::AdjustMovieOffset(_) | PlayingMusicAction::ResetMovieOffset) => {
                if let Err(e)=self.movie.action(&action){self.report_error(e.to_string(),cx);}
            }
            PlayingMusicAction::SeekToLyricLine(idx)=>{
                let m=&self.playing_music.read(cx).model;
                if let Some(time)=m.lines.get(idx).and_then(|l|l.start_sec) && m.duration_sec>0. {
                    self.seek_ratio(((time-m.lyric_offset_seconds)/m.duration_sec).clamp(0.,1.),cx);
                }
            }
            PlayingMusicAction::ToggleFavorite => self.toggle_favorite(cx),
            PlayingMusicAction::SetVolume(volume) => self.set_volume(volume, cx),
            PlayingMusicAction::ToggleMute => self.toggle_user_mute(cx),
            action @ (PlayingMusicAction::ToggleTranslation | PlayingMusicAction::ToggleRomanization) => {
                let translation = action == PlayingMusicAction::ToggleTranslation;
                let m = &self.playing_music.read(cx).model;
                let mut shown = (m.show_translation, m.show_romanization);
                if let Some(rt) = &self.runtime {
                    if let Err(e) = rt.app().lyrics().toggle_display_layer(if translation { 1 } else { 2 }) {
                        return self.report_error(e.to_string(), cx);
                    }
                    shown = rt.app().lyrics().display_preferences();
                } else if translation {
                    shown.0 = !shown.0;
                } else {
                    shown.1 = !shown.1;
                }
                self.playing_music.update(cx, |p, cx| {
                    p.show_lyric_layers(shown.0, shown.1);
                    cx.notify();
                });
            }
            PlayingMusicAction::SetLayout(layout) => self.set_playing_layout(layout, cx),
            PlayingMusicAction::ToggleMvOriginalAudio => {
                if let Some(rt)=self.runtime.as_ref()&&let Err(e)=self.movie.toggle_audio(rt){self.report_error(e.to_string(),cx);}
            }
        }
    }

    pub(super) fn handle_mini_command(&mut self, cmd: MiniPlayerCommand, cx: &mut Context<Self>) {
        match cmd {
            MiniPlayerCommand::TogglePlay => self.toggle_play_pause(cx),
            MiniPlayerCommand::Play => self.set_playing(true, cx),
            MiniPlayerCommand::Pause => self.set_playing(false, cx),
            MiniPlayerCommand::Previous => self.step_track(-1, cx),
            MiniPlayerCommand::Next => self.step_track(1, cx),
            MiniPlayerCommand::CyclePlayMode => self.cycle_play_mode(cx),
            MiniPlayerCommand::ToggleFavorite => self.toggle_favorite(cx),
            MiniPlayerCommand::Seek { value } => self.seek_seconds(value, cx),
            MiniPlayerCommand::SetVolume { value } => self.set_volume(value, cx),
            MiniPlayerCommand::SetPlayMode { value } => {
                use twilight_windows::common::MiniPlayerPlayMode as Mode;
                let mode=match value {
                    Mode::Sequential=>PlaybackOrderMode::Sequential,
                    Mode::ListLoop=>PlaybackOrderMode::ListLoop,
                    Mode::Repeat=>PlaybackOrderMode::Repeat,
                    Mode::Shuffle=>PlaybackOrderMode::Shuffle,
                    Mode::Heart=>PlaybackOrderMode::Heart,
                };
                if let Some(runtime)=self.runtime.clone() {
                    match runtime.app().playback().set_play_mode(mode) {
                        Ok(state)=>self.project_playback(&runtime,&state,cx),
                        Err(error)=>self.report_error(format!("切换播放模式失败：{error}"),cx),
                    }
                } else {
                    self.shell.update(cx,|sh,_|sh.model.playback.play_mode=match mode {
                        PlaybackOrderMode::Sequential=>PlayModeKind::Sequential,
                        PlaybackOrderMode::ListLoop=>PlayModeKind::ListLoop,
                        PlaybackOrderMode::Repeat=>PlayModeKind::RepeatOne,
                        PlaybackOrderMode::Shuffle=>PlayModeKind::Shuffle,
                        PlaybackOrderMode::Heart=>PlayModeKind::Heart,
                    });
                    self.sync_secondary_windows(cx);
                }
            },
        }
    }

    pub(super) fn handle_lyrics_transport(
        &mut self,
        act: DesktopLyricsTransportAction,
        cx: &mut Context<Self>,
    ) {
        match act {
            DesktopLyricsTransportAction::PlayPause => self.toggle_play_pause(cx),
            DesktopLyricsTransportAction::Previous => self.step_track(-1, cx),
            DesktopLyricsTransportAction::Next => self.step_track(1, cx),
        }
    }

    pub(super) fn open_or_focus_mini_player(&mut self, cx: &mut Context<Self>) {
        if let Some(handle)=self.mini_player_win {
            if handle.update(cx,|_,w,_|{
                #[cfg(windows)]
                if let Some(hwnd)=crate::capture::extract_window_hwnd(w){unsafe{
                    use windows::Win32::UI::WindowsAndMessaging::{IsIconic,ShowWindow,SW_RESTORE};
                    if IsIconic(hwnd).as_bool(){let _=ShowWindow(hwnd,SW_RESTORE);}
                }}
                w.activate_window()
            }).is_ok(){return}
            self.mini_player_win=None;
        }
        let settings = self
            .runtime
            .as_ref()
            .and_then(|rt| {
                let v = twilight_core::onboarding::effective_mini(&rt.app().settings().snapshot());
                serde_json::from_value::<MiniPlayerSettings>(v)
                    .map_err(|e| tracing::warn!(%e,"invalid mini player profile"))
                    .ok()
            })
            .unwrap_or_default()
            .normalized();
        let display = if (settings.window_x, settings.window_y) != (-1, -1) {
            twilight_windows::companion_drag::saved_display(
                settings.window_display.as_deref(),
                LogicalRect::new(
                    settings.window_x,
                    settings.window_y,
                    settings.window_width,
                    settings.window_height,
                ),
                cx,
            )
        } else {
            self.main_display.and_then(|id| cx.find_display(id))
        }
        .or_else(|| cx.primary_display());
        let Some(display) = display else { return };
        let area = display.visible_bounds();
        let work_area = LogicalRect::new(
            area.left().as_f32().round() as i32,
            area.top().as_f32().round() as i32,
            area.size.width.as_f32().round() as i32,
            area.size.height.as_f32().round() as i32,
        );
        let mut opts = MiniPlayerWindow::window_options(&settings, work_area);
        opts.display_id = Some(display.id());
        let eq = self.event_queue.clone();
        let snap = self.current_mini_snapshot(cx);
        let restore = cx.try_global::<SessionContext>().cloned();
        let close = restore.clone();
        let callbacks = MiniPlayerCallbacks {
            on_return_to_main: restore.map(|context| {
                Arc::new(move || context.send(SessionCommand::ReturnFromMini))
                    as Arc<dyn Fn() + Send + Sync>
            }),
            on_close: close.map(|context| {
                Arc::new(move || context.send(SessionCommand::CloseMini))
                    as Arc<dyn Fn() + Send + Sync>
            }),
            on_command: Some(Arc::new(move |cmd| {
                push_event(&eq, AppEvent::MiniCommand(cmd));
            })),
            ..mini_preferences::editor_callbacks(self.runtime.clone(), self.event_queue.clone())
        };
        let on_window_close = callbacks.on_return_to_main.clone();
        let motion = self.runtime.as_ref().map(|rt|rt.app().settings().snapshot().motion_preference).unwrap_or_default();
        if let Ok(handle) = cx.open_window_sync(opts, move |window, cx| {
            if let Some(restore) = on_window_close {
                window.on_window_should_close(cx, move |_, _| {
                    restore();
                    false
                });
            }
            window.set_window_title("Twilight Echo Mini Player");
            cx.new(|_| {
                let mut w = MiniPlayerWindow::new(settings, work_area, callbacks);
                w.set_motion_preference(motion, reduced_motion());
                w.set_state(snap, now_epoch_ms().max(0) as u64);
                w
            })
        }) {
            self.mini_player_win = Some(handle);
        }
    }

    pub(crate) fn close_mini_player(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.mini_player_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    pub(super) fn show_lyric_indicator(&mut self,on:bool,cx:&mut Context<Self>){
        self.shell.update(cx,|sh,cx|{if sh.model.playback.desktop_lyrics_on!=on{sh.model.playback.desktop_lyrics_on=on;cx.notify();}});
        self.lyric_deck.update(cx,|deck,cx|{if deck.desktop!=on{deck.desktop=on;cx.notify();}});
    }
    pub(crate) fn open_or_focus_desktop_lyrics(&mut self, cx: &mut Context<Self>) {
        if self.desktop_lyrics_win.is_some_and(|h|h.entity(cx).is_ok()) {
            return;
        }
        let clock = self.runtime.as_ref().map(|rt|crate::desktop_lyrics_preferences::clock(
            &rt.app().playback().snapshot().clock,now_epoch_ms().max(0) as u64)).unwrap_or(self.seed_bundle.desktop_lyrics_clock);
        match crate::desktop_lyrics_preferences::open_window(self.runtime.clone(),self.event_queue.clone(),
            self.seed_bundle.desktop_lyrics_session.clone(),clock,cx) {
            Ok(handle)=>{self.desktop_lyrics_win=Some(handle);self.show_lyric_indicator(true,cx);}
            Err(e)=>self.report_error(e.to_string(),cx),
        }
    }

    pub(crate) fn sync_desktop_lyrics_preferences(&mut self, cx: &mut Context<Self>) {
        self.refresh_settings_projection();
        let Some(rt) = &self.runtime else { return; };
        match crate::desktop_lyrics_preferences::presentation(&rt.app().settings().snapshot()) {
            Ok(s) if !s.enabled => self.close_desktop_lyrics(cx),
            Ok(s) => {
                if let Some(h) = self.desktop_lyrics_win {
                    let _ = h.update(cx, |v, _, cx| { v.accept_settings(s); cx.notify(); });
                } else { self.open_or_focus_desktop_lyrics(cx); }
            }
            Err(e) => self.report_error(e.to_string(), cx),
        }
        cx.notify();
    }

    pub(super) fn close_desktop_lyrics(&mut self, cx: &mut Context<Self>) {
        self.show_lyric_indicator(false,cx);
        if let Some(handle) = self.desktop_lyrics_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    pub(super) fn open_or_focus_dynamic_island(&mut self, cx: &mut Context<Self>) {
        if self.dynamic_island_win.is_some() {
            return;
        }
        let config = DynamicIslandConfig::default().normalized();
        let Some(display) = cx.displays().into_iter().find(|d| Some(d.id()) == self.main_display)
            .or_else(|| cx.primary_display()) else { return };
        let area = display.visible_bounds();
        let bounds = LogicalRect::new(
            area.left().as_f32().round() as i32,
            area.top().as_f32().round() as i32,
            area.size.width.as_f32().round() as i32,
            area.size.height.as_f32().round() as i32,
        );
        let mut opts = DynamicIslandWindow::window_options(&config, bounds);
        opts.display_id = Some(display.id());
        let eq = self.event_queue.clone();
        let snap = self.current_mini_snapshot(cx);
        let lyrics = self.seed_bundle.dynamic_island_lyrics.clone();
        self.island_wave_energies = [0.0; 6];
        let wave_energies = self.island_wave_energies;
        let callbacks = DynamicIslandCallbacks {
            on_command: Some(Arc::new(move |cmd| {
                push_event(&eq, AppEvent::MiniCommand(cmd));
            })),
            ..Default::default()
        };
        if let Ok(handle) = cx.open_window_sync(opts, move |_, cx| {
            cx.new(|_| {
                let mut w = DynamicIslandWindow::new(config, bounds, callbacks);
                w.set_state(snap, now_epoch_ms().max(0) as u64);
                w.lyrics = lyrics;
                w.set_wave_energies(&wave_energies);
                w.set_expanded(true, Instant::now());
                w
            })
        }) {
            self.dynamic_island_win = Some(handle);
        }
    }

    pub(super) fn close_all_companion_windows(&mut self, cx: &mut Context<Self>) {
        self.close_mini_player(cx);
        self.close_desktop_lyrics(cx);
        if let Some(handle) = self.dynamic_island_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    pub(super) fn current_mini_snapshot(&self, cx: &App) -> MiniPlayerStateSnapshot {
        let sh = &self.shell.read(cx).model;
        // The session also publishes this projection while the main window is unloaded.
        // Keep transport and provider metadata identical across that lifecycle boundary.
        if let Some(runtime) = &self.runtime {
            let mut snap = live_mini_snapshot(runtime);
            if let Some(color) = sh.hifi.cover_color {
                snap.dominant_color = format!("#{color:06x}");
            }
            return snap;
        }
        let pb = &sh.playback;
        let mut snap = self.seed_bundle.mini_player_snapshot.clone();
        if let Some(color) = sh.hifi.cover_color {
            snap.dominant_color = format!("#{color:06x}");
        }
        snap.queue_length = sh.queue.total;
        snap.queue_index = sh
            .queue
            .current_index
            .and_then(|i| isize::try_from(i).ok())
            .unwrap_or(-1);
        snap.favorite_available = pb.favorite_supported && pb.track_id.is_some();
        snap.captured_at_ms = Some(now_epoch_ms().max(0) as u64);
        snap.is_playing = pb.is_playing;
        snap.is_loading = pb.is_buffering;
        snap.is_live = pb.is_live;
        snap.locale = sh.locale;
        snap.current_time = pb.position_sec;
        snap.duration = pb.duration_sec;
        snap.volume = f64::from(pb.volume);
        snap.favorite_liked = pb.is_favorite;
        snap.play_mode = match pb.play_mode {
            PlayModeKind::Sequential => MiniPlayerPlayMode::Sequential,
            PlayModeKind::ListLoop => MiniPlayerPlayMode::ListLoop,
            PlayModeKind::RepeatOne => MiniPlayerPlayMode::Repeat,
            PlayModeKind::Shuffle => MiniPlayerPlayMode::Shuffle,
            PlayModeKind::Heart => MiniPlayerPlayMode::Heart,
        };
        snap.track =
            pb.track_id
                .as_ref()
                .map(|id| twilight_windows::common::MiniPlayerTrackSnapshot {
                    id: id.clone(),
                    title: pb.title.clone(),
                    artist: pb.artist.clone(),
                    album: pb.album.clone(),
                    album_artist: String::new(),
                    track_number: 0,
                    cover: pb.cover_url.clone(),
                    format: (!sh.hifi.codec.is_empty()).then(|| sh.hifi.codec.clone()),
                    sample_rate: (sh.hifi.sample_rate_hz > 0).then_some(sh.hifi.sample_rate_hz),
                    bit_depth: u8::try_from(sh.hifi.bit_depth)
                        .ok()
                        .filter(|depth| *depth > 0),
                    cover_source: None,
                });
        snap.normalized()
    }

    pub(super) fn sync_secondary_windows(&self, cx: &mut Context<Self>) {
        if self.mini_player_win.is_none() && self.dynamic_island_win.is_none() && self.desktop_lyrics_win.is_none() {
            return;
        }
        let playback = self.runtime.as_ref().and_then(|r| r.app().playback().try_shared_snapshot());
        self.project_secondary_windows(playback.as_deref(), cx);
    }

    pub(super) fn project_secondary_windows(
        &self,
        playback: Option<&twilight_core::PlaybackCoordinatorState>,
        cx: &mut Context<Self>,
    ) {
        let show_mini = self.mini_player_win.is_some() || self.dynamic_island_win.is_some();
        if !show_mini && self.desktop_lyrics_win.is_none() {
            return;
        }
        let now_ms = now_epoch_ms().max(0) as u64;
        let snap = if show_mini {
            match (&self.runtime, playback) {
                (Some(rt), Some(state)) => {
                    let mut snap = mini_snapshot_from_state(rt, state, now_ms);
                    if let Some(color) = self.shell.read(cx).model.hifi.cover_color {
                        snap.dominant_color = format!("#{color:06x}");
                    }
                    Some(snap)
                }
                (None, _) => Some(self.current_mini_snapshot(cx)),
                _ => None,
            }
        } else {
            None
        };
        if let (Some(handle), Some(snap)) = (&self.mini_player_win, snap.as_ref()) {
            let s = snap.clone();
            let motion = self.runtime.as_ref().map(|rt|rt.app().settings().shared_snapshot().motion_preference).unwrap_or_default();
            let _ = handle.update(cx, |w, _, cx| {
                let motion_changed = w.set_motion_preference(motion, reduced_motion());
                if w.state.needs_repaint(&s) {
                    w.set_state(s, now_ms);
                    cx.notify();
                } else if motion_changed {
                    cx.notify();
                }
            });
        }
        if let Some(handle) = &self.desktop_lyrics_win
            && let Some(clock) = playback.map(|s| crate::desktop_lyrics_preferences::clock(
                &s.clock, now_ms)).or_else(|| self.runtime.is_none().then_some(self.seed_bundle.desktop_lyrics_clock))
        {
            let _ = handle.update(cx, |w, _, cx| {
                if w.push_clock(clock) {
                    cx.notify();
                }
            });
        }
        if let (Some(handle), Some(snap)) = (&self.dynamic_island_win, snap) {
            let wave_energies = self.island_wave_energies;
            let s = snap;
            let _ = handle.update(cx, |w, _, cx| {
                let changed = w.state.needs_repaint(&s);
                if changed {
                    w.set_state(s, now_ms);
                }
                if w.set_wave_energies(&wave_energies) || changed {
                    cx.notify();
                }
            });
        }
    }

    // Electron handles Ctrl+W before renderer inputs; keep the native shortcut usable in editors.
    pub(super) fn handle_window_shortcut(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = ev.keystroke.modifiers;
        if ev.keystroke.key.eq_ignore_ascii_case("w")
            && modifiers.control && !modifiers.platform && !modifiers.alt && !modifiers.shift
        {
            window.prevent_default();
            cx.stop_propagation();
            if !ev.is_held && self.shortcut_enabled("closeWindow") {
                self.handle_shell_action(ShellAction::WindowClose, window, cx);
            }
            return;
        }
        match ev.keystroke.key.as_str() {
            "tab" | "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" => {
                self.keyboard_focus = true;
            }
            // A click leaves its button or list focused, and that control would swallow the next
            // Space. Only a control reached from the keyboard keeps Space for itself.
            "space" if !modifiers.modified() && !self.keyboard_focus && self.space_plays(window, cx) => {
                window.prevent_default();
                cx.stop_propagation();
                if !ev.is_held {
                    self.toggle_play_pause(cx);
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn space_plays(&self, window: &Window, cx: &App) -> bool {
        self.shortcut_enabled("playbackSpace")
            && !self.rhine.active
            && self.lyric_editor.is_none()
            && !(self.sdk_collection.is_some() && self.shared.lock().is_ok_and(|s| s.active_tool.is_none()))
            && !self.welcome_active()
            && self.dialogs_host.read(cx).model.active_dialog.is_none()
            && !twilight_ui::settings_text_input::takes_plain_keys(window, cx)
    }

    fn shortcut_enabled(&self, id: &str) -> bool {
        self.runtime.as_ref().is_none_or(|runtime| {
            runtime.app().settings().snapshot().shortcut_enabled.get(id) != Some(&false)
        })
    }

    pub(super) fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // Descendant editors/dialogs get the first chance to handle their own traversal.
        // Unhandled Tab uses the rendered window's order, including dynamically mounted cards.
        if ev.keystroke.key == "tab"
            && !ev.keystroke.modifiers.control
            && !ev.keystroke.modifiers.platform
            && !ev.keystroke.modifiers.alt
        {
            _window.prevent_default();
            cx.stop_propagation();
            let mut visited = Vec::new();
            loop {
                if ev.keystroke.modifiers.shift { _window.focus_prev(cx); }
                else { _window.focus_next(cx); }
                let scene_focused = self.rhine.active && self.rhine.host_panel
                    && self.rhine.view.as_ref().is_some_and(|view| {
                        use gpui::Focusable;
                        view.read(cx).focus_handle(cx).contains_focused(_window, cx)
                    });
                if !scene_focused { break; }
                let current = _window.focused(cx);
                if current.is_none() || visited.contains(&current) {
                    if let Some(scope) = &self.rhine.console_focus { _window.focus(scope, cx); }
                    break;
                }
                visited.push(current);
            }
            return;
        }
        // A full experience owns its document shortcuts; leave ordinary keys
        // propagating so the native text/IME handler still receives characters.
        if self.sdk_collection.is_some() && self.shared.lock().is_ok_and(|s|s.active_tool.is_none()){return;}
        if self.lyric_editor.is_some(){return}

        if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::OnboardingWizard)||self.welcome_active(){return}
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        if ctrl && key.eq_ignore_ascii_case("k") {
            let dialog = self.dialogs_host.read(cx).model.active_dialog;
            if ev.keystroke.modifiers.control == ev.keystroke.modifiers.platform
                || ev.keystroke.modifiers.alt
                || ev.keystroke.modifiers.shift
                || ev.is_held
                || dialog.is_some_and(|dialog| dialog != DialogKind::CommandPalette)
                || self.runtime.as_ref().is_some_and(|runtime| {
                    runtime
                        .app()
                        .settings()
                        .snapshot()
                        .shortcut_enabled
                        .get("commandPalette")
                        == Some(&false)
                })
            {
                return;
            }
            self.dialogs_host.update(cx, |dh, _| {
                dh.model.active_dialog = match dh.model.active_dialog {
                    Some(DialogKind::CommandPalette) => None,
                    _ => Some(DialogKind::CommandPalette),
                };
                dh.model.command_query.clear();
                dh.model.command_palette = Default::default();
            });
            if self.dialogs_host.read(cx).model.active_dialog.is_none() {
                if let Some(cancel) = self.palette_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.palette_request += 1;
                _window.focus(&self.focus_handle, cx);
            } else {
                self.load_palette_playlists(cx);
                self.search_palette(cx);
            }
            cx.stop_propagation();
            cx.notify();
        } else if !ev.is_held
            && !ctrl
            && ev.keystroke.modifiers.alt
            && !ev.keystroke.modifiers.shift
            && key == "left"
            && self.dialogs_host.read(cx).model.active_dialog.is_none()
            && self.shell.read(cx).model.can_go_back
        {
            self.handle_shell_action(ShellAction::NavigateBack, _window, cx);
            cx.stop_propagation();
        } else if twilight_ui::settings_text_input::is_editing(_window, cx) {
            return;
        } else if key == "?" {
            self.dialogs_host.update(cx, |dh, _| {
                dh.model.active_dialog = Some(DialogKind::ShortcutCheatSheet);
            });
            cx.notify();
        } else if key == "escape" {
            if self.dialogs_host.read(cx).model.active_dialog.is_some() {
                self.handle_dialog_action(DialogsAction::DismissModal, cx);
            } else if self.shell.read(cx).model.volume_drawer_open {
                self.shell.update(cx, |s, _| s.model.volume_drawer_open = false);
                cx.stop_propagation();
            } else if self.shell.read(cx).model.window.immersive {
                if self.playing_music.update(cx,|p,_|p.dismiss_stage_menu()){cx.stop_propagation();}
                else if self.shell.read(cx).model.window.mv_cinema_active && !ev.is_held{
                    self.handle_playing_action(PlayingMusicAction::SetMvMode(twilight_gpu_fx::MvDisplayMode::Ambient),cx);cx.stop_propagation();
                }else if !ev.is_held{self.set_playing_page_open(false, cx);}

            } else if !ev.is_held && self.shell.read(cx).model.can_go_back {
                self.handle_shell_action(ShellAction::NavigateBack,_window,cx);
                cx.stop_propagation();
            }
            cx.notify();
        } else if key == "space"
            && !ev.is_held
            && !ev.keystroke.modifiers.modified()
            && self.shortcut_enabled("playbackSpace")
            && self.dialogs_host.read(cx).model.active_dialog.is_none()
            // GPUI synthesizes a click on key-up for a focused button. Space must
            // belong to that control, without also changing playback on key-down.
            && _window.focused(cx).is_none_or(|focus| focus == self.focus_handle)
        {
            _window.prevent_default();
            cx.stop_propagation();
            self.toggle_play_pause(cx);
            cx.notify();
        }
    }

    pub(super) fn dispatch_window_event(
        &mut self,
        event: AppEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AppEvent::NavigationSaved(result) => match result {
                Ok(preferences) => {
                    let pages = crate::navigation_projection::project_catalog(&preferences,&self.dialogs_host.read(cx).model.navigation_editor.catalog,self.shell.read(cx).model.locale);
                    self.shell.update(cx, |shell, cx| {
                        for page in pages.iter().filter(|page| page.visible) {
                            let was_visible = shell
                                .model
                                .pages
                                .iter()
                                .any(|old| old.id == page.id && old.visible);
                            if !was_visible
                                && let Some(group) = &page.group_id
                                && !shell.model.expanded_groups.contains(group)
                            {
                                shell.model.expanded_groups.push(group.clone());
                            }
                        }
                        shell.model.pages = pages;
                        cx.notify();
                    });
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.navigation_editor.pending = false;
                        host.model.active_dialog = None;
                        cx.notify();
                    });
                }
                Err(error) => self.dialogs_host.update(cx, |host, cx| {
                    host.model.navigation_editor.pending = false;
                    host.model.navigation_editor.error = format!("无法保存页面配置：{error}");
                    cx.notify();
                }),
            },
            AppEvent::PalettePlaylistsFinished(request, result) => {
                if request == self.palette_playlists_request
                    && self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::CommandPalette)
                {
                    self.dialogs_host.update(cx, |host, cx| {
                        match result {
                            Ok(rows) => host.model.command_palette.local_playlists = rows,
                            Err(error) => host.model.command_palette.error = Some(error),
                        }
                        cx.notify();
                    });
                    self.refresh_palette(cx);
                }
            }
            AppEvent::PaletteSearchFinished(request, result) => {
                if request == self.palette_request
                    && self.dialogs_host.read(cx).model.active_dialog
                        == Some(DialogKind::CommandPalette)
                    && !self.dialogs_host.read(cx).model.command_palette.composing
                {
                    if let Ok(page) = &result {
                        self.palette_song_page = page.songs.clone();
                    }
                    self.dialogs_host.update(cx, |host, cx| {
                        let model = &mut host.model.command_palette;
                        model.loading = false;
                        match result {
                            Ok(page) => {
                                model.media = page.rows;
                                model.media_has_more = page.has_more;
                                model.provider_errors = page.provider_errors;
                            }
                            Err(error) => model.error = Some(error),
                        }
                        cx.notify();
                    });
                    self.refresh_palette(cx);
                }
            }
            AppEvent::PaletteCommandFinished(request, result) => {
                if request == self.palette_request
                    && self.dialogs_host.read(cx).model.active_dialog
                        == Some(DialogKind::CommandPalette)
                {
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.command_palette.busy = false;
                        match result {
                            Ok(()) => host.model.active_dialog = None,
                            Err(error) => host.model.command_palette.error = Some(error),
                        };
                        cx.notify();
                    });
                    if self.dialogs_host.read(cx).model.active_dialog.is_none() {
                        window.focus(&self.focus_handle, cx);
                    }
                    if let Some(runtime) = self.runtime.clone() {
                        self.refresh_playback(&runtime, cx);
                    }
                }
            }
            AppEvent::WorkspaceFinished { request, result } => {
                if request == self.workspace_request {
                    self.workspace_cancel = None;
                    self.dialogs_host.update(cx, |host, cx| {
                        let model = &mut host.model.queue_workspace;
                        model.pending = false;
                        model.restoring = false;
                        match result {
                            Ok((snapshot, restored, message)) => {
                                if model.selected.as_ref().is_some_and(|id| {
                                    !snapshot.data.sessions.iter().any(|s| &s.id == id)
                                }) {
                                    model.selected = None;
                                    model.deleting = false;
                                }
                                model.snapshot = Some(snapshot);
                                model.restore_result = restored;
                                model.message = message;
                                model.operation_error = None;
                            }
                            Err(error) => model.operation_error = Some(error),
                        }
                        cx.notify();
                    });
                    if let Some(runtime) = self.runtime.clone() {
                        self.refresh_playback(&runtime, cx);
                    }
                }
            }
            AppEvent::QueueUndoFinished {
                queue_id,
                revision,
                result,
            } => {
                if let Some(runtime) = self.runtime.clone() {
                    self.refresh_playback(&runtime, cx);
                }
                self.shell.update(cx, |shell, cx| {
                    shell.model.queue.busy = false;
                    if shell.model.queue.queue_id == queue_id {
                        shell.model.queue.error = result.err().map(|error| {
                            if shell.model.queue.revision == revision {
                                format!("撤销失败：{error}；可重试或刷新队列")
                            } else {
                                format!("队列已变化：{error}；请检查当前队列后继续")
                            }
                        });
                    }
                    cx.notify();
                });
                self.sync_queue_workspace(cx);
            }
            AppEvent::QueueRowEdited { queue_id, result } => {
                if let Some(runtime) = self.runtime.clone()
                    && let Some(state) = runtime.app().playback().try_snapshot()
                {
                    self.project_playback_clock(&runtime, &state, false, None, cx);
                }
                self.shell.update(cx,|shell,cx| {
                    shell.model.queue.busy=false;
                    if shell.model.queue.queue_id==queue_id {shell.model.queue.error=result.err();}
                    cx.notify();
                });
            }
            AppEvent::PlayingLyricsLoading(generation,id,n)=>{
                if self.playing_lyrics.accepts(generation,&id,self.shell.read(cx).model.playback.track_id.as_deref()){
                    self.playing_lyrics.attempt=n;
                    self.publish_live_lyrics(Some(&id),None,twilight_pages::playing_music::stage::LyricReadState::Loading,cx);
                }
            }
            AppEvent::PlayingLyricsReady(generation,id,n,result)=>{
                if self.playing_lyrics.accepts(generation,&id,self.shell.read(cx).model.playback.track_id.as_deref()) {
                    use twilight_pages::playing_music::stage::LyricReadState as Status;
                    self.playing_lyrics.attempt=n;
                    self.playing_lyrics.source=result.as_ref().ok().and_then(|s|s.original_source);
                    let status=match &result{Ok(s)=>s.failed_source.map_or(Status::Ready,|source|Status::Failed(format!("{source:?}"))),Err(e)=>Status::Failed(e.clone())};
                    self.publish_live_lyrics(Some(&id),result.as_deref().ok(),status,cx);
                }
            }
            AppEvent::CoverColorReady(url, color) => {
                let m = &self.shell.read(cx).model;
                if m.playback.cover_url.as_ref() == Some(&url) {
                    let use_cover_theme = m.hifi.use_cover_theme;
                    self.shell.update(cx, |sh, cx| {
                        sh.model.hifi.cover_color = color;
                        cx.notify();
                    });
                    if use_cover_theme {
                        self.playing_music.update(cx, |page, cx| {
                            page.stage.fallback_color = color.unwrap_or(0x1a73e8);
                            cx.notify();
                        });
                    }
                }
            }
            AppEvent::Playing(action) => self.handle_playing_action(action, cx),
            AppEvent::LyricEditor(crate::lyric_editor::Signal::Close)=>self.close_lyric_editor(cx),
            AppEvent::LyricDeck(crate::lyric_deck::Signal::Desktop)=>self.handle_shell_action(ShellAction::ToggleDesktopLyrics,window,cx),
            AppEvent::LyricDeck(crate::lyric_deck::Signal::Settings)=>self.handle_shell_action(ShellAction::OpenPlaybackSettings,window,cx),
            AppEvent::LyricDeck(crate::lyric_deck::Signal::Style)=>{
                if self.lyric_editor.is_none(){self.shell.update(cx,|sh,cx|{sh.hifi_hidden_for_lyrics=true;cx.notify();});self.handle_playing_action(PlayingMusicAction::ToggleCustomizer,cx);}
            },
            AppEvent::LyricDeck(crate::lyric_deck::Signal::Reload)|AppEvent::LyricEditor(crate::lyric_editor::Signal::RefreshLyrics)=>{
                if let Some(rt)=self.runtime.clone(){
                    let s=rt.app().playback().snapshot();let current=s.window.as_ref().and_then(|w|w.current.as_ref());
                    self.sync_live_lyrics(current,cx);
                }
            }
            AppEvent::MiniPreferencesChanged => {
                if let Some(settings) = self
                    .runtime
                    .as_ref()
                    .and_then(|r| mini_preferences::parsed(&r.app().settings().snapshot()).ok())
                {
                    if let Ok(shared) = self.shared.lock() {
                        shared.appearance_mini.update(cx,|v,cx|{v.accept(&settings);cx.notify()});
                        shared.inline_mini.update(cx, |v, cx| {
                            v.accept(&settings);
                            cx.notify()
                        });
                    }
                    if let Some(h) = self.mini_player_win {
                        let _ = h.update(cx, |v, _, cx| {
                            v.accept_shared_preferences(&settings);
                            cx.notify()
                        });
                    }
                }
            }
            AppEvent::MiniCommand(cmd) => self.handle_mini_command(cmd, cx),
            AppEvent::LyricsTransport(act) => self.handle_lyrics_transport(act, cx),
            AppEvent::ShowDesktopLyrics(show) => {
                if show {
                    self.open_or_focus_desktop_lyrics(cx);
                } else {
                    self.close_desktop_lyrics(cx);
                }
            }
            AppEvent::ShowMiniPlayer(show) => {
                if show {
                    self.open_or_focus_mini_player(cx);
                } else {
                    self.close_mini_player(cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_window_shell_action(&mut self, action: ShellAction, cx: &mut Context<Self>) {
        match action {
            ShellAction::OpenNavigationEditor => {
                let saved = self
                    .runtime
                    .as_ref()
                    .map(|runtime| runtime.app().settings().snapshot().navigation_pages)
                    .unwrap_or_default();
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.navigation_editor =
                        twilight_pages::navigation_editor::NavigationEditorModel::with_catalog(&saved,dh.model.navigation_editor.catalog.clone());
                    dh.model.active_dialog = Some(DialogKind::NavigationPages);
                });
            }
            ShellAction::QueueUndo { queue_id, revision } => {
                let Some(runtime) = self.runtime.clone() else {
                    return;
                };
                if self.shell.read(cx).model.queue.busy {
                    return;
                }
                self.shell.update(cx, |shell, cx| {
                    shell.model.queue.busy = true;
                    shell.model.queue.error = None;
                    cx.notify();
                });
                self.sync_queue_workspace(cx);
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let id = queue_id.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        runtime
                            .app()
                            .playback()
                            .undo_queue(&id, revision as i64)
                            .map(|_| ())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                    push_event(
                        &queue,
                        AppEvent::QueueUndoFinished {
                            queue_id,
                            revision,
                            result,
                        },
                    );
                })
                .detach();
            }
            ShellAction::QueueSavePlaylist => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::QueueSavePlaylist);
                });
            }
            ShellAction::QueueOpenSessions => {
                self.open_queue_workspace(false, cx);
            }
            ShellAction::ToggleDesktopLyrics => {
                if let Some(rt)=&self.runtime {
                    let enabled=rt.app().settings().snapshot().desktop_lyrics.as_ref().is_some_and(|s|s["enabled"]==true);
                    self.change_boolean_setting("desktopLyrics",!enabled,cx);
                } else if self.desktop_lyrics_win.is_some(){self.close_desktop_lyrics(cx);}
                else{self.open_or_focus_desktop_lyrics(cx);}
            }
            ShellAction::OpenMiniPlayer => {
                if cx.try_global::<SessionContext>().is_some() {
                    crate::desktop_session::request(cx, SessionCommand::EnterMiniPlayer);
                } else {
                    self.open_or_focus_mini_player(cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_window_dialog_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        match action {
            DialogsAction::WorkspaceName(name) => self
                .dialogs_host
                .update(cx, |host, cx| {
                    host.model.queue_workspace.name = name;
                    cx.notify();
                }),
            DialogsAction::WorkspaceSelect(id) => self.dialogs_host.update(cx, |host, cx| {
                let model = &mut host.model.queue_workspace;
                if let Some(session) = model
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.data.sessions.iter().find(|s| s.id == id))
                {
                    model.name = session.name.clone();
                    model.selected = Some(id);
                    model.deleting = false;
                    cx.notify();
                }
            }),
            DialogsAction::WorkspaceDeleteReview(value) => {
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.queue_workspace.deleting = value;
                    cx.notify();
                })
            }
            DialogsAction::WorkspaceCancelRestore => {
                if let Some(cancel) = &self.workspace_cancel {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
            }
            action @ (DialogsAction::WorkspaceSave(_)
            | DialogsAction::WorkspaceRename
            | DialogsAction::WorkspaceDelete
            | DialogsAction::WorkspaceRestore(_)
            | DialogsAction::WorkspaceReload) => self.start_workspace_action(action, cx),
            DialogsAction::QueueUndo { queue_id, revision } => push_event(
                &self.event_queue,
                AppEvent::Shell(ShellAction::QueueUndo { queue_id, revision }),
            ),
            DialogsAction::QueueHistoryTab(history) => self.dialogs_host.update(cx, |host, cx| {
                host.model.queue_workspace.history_tab = history;
                host.model.queue_workspace.restore_result = None;
                cx.notify();
            }),
            DialogsAction::ToggleNavigationPage(id) => self.dialogs_host.update(cx, |host, cx| {
                if host.model.active_dialog == Some(DialogKind::NavigationPages) {
                    host.model.navigation_editor.toggle(&id);
                    cx.notify();
                }
            }),
            DialogsAction::MoveNavigationPage { id, target } => {
                self.dialogs_host.update(cx, |host, cx| {
                    if host.model.active_dialog == Some(DialogKind::NavigationPages) {
                        host.model.navigation_editor.move_to(&id, &target);
                        cx.notify();
                    }
                })
            }
            DialogsAction::StepNavigationPage { id, offset } => {
                self.dialogs_host.update(cx, |host, cx| {
                    if host.model.active_dialog == Some(DialogKind::NavigationPages) {
                        host.model.navigation_editor.step(&id, offset);
                        cx.notify();
                    }
                })
            }
            DialogsAction::ResetNavigationPages => self.dialogs_host.update(cx, |host, cx| {
                if host.model.active_dialog == Some(DialogKind::NavigationPages) {
                    host.model.navigation_editor.reset();
                    cx.notify();
                }
            }),
            DialogsAction::SetCommandQuery(q) => {
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::CommandPalette)
                    && !self.dialogs_host.read(cx).model.command_palette.busy
                {
                    self.dialogs_host.update(cx, |host, _| {
                        host.model.command_query = q;
                        host.model.command_palette.offset = 0;
                        host.model.command_palette.selected = 0;
                    });
                    if !self.dialogs_host.read(cx).model.command_palette.composing {
                        self.search_palette(cx);
                    }
                }
            }
            DialogsAction::CommandCompositionStarted => {
                let host = self.dialogs_host.read(cx);
                if host.model.active_dialog != Some(DialogKind::CommandPalette)
                    || host.model.command_palette.busy || host.model.command_palette.composing
                {
                    return;
                }
                self.dialogs_host.update(cx, |host, _| {
                    host.model.command_palette.composing = true;
                });
                self.search_palette(cx);
            }
            DialogsAction::CommandCompositionEnded(query) => {
                let host = self.dialogs_host.read(cx);
                if host.model.active_dialog != Some(DialogKind::CommandPalette)
                    || !host.model.command_palette.composing
                {
                    return;
                }
                self.dialogs_host.update(cx, |host, _| {
                    host.model.command_query = query;
                    let model = &mut host.model.command_palette;
                    model.composing = false;
                    model.offset = 0;
                    model.selected = 0;
                });
                self.search_palette(cx);
            }
            DialogsAction::CommandCompositionUpdated(query) => {
                let host = self.dialogs_host.read(cx);
                if host.model.active_dialog != Some(DialogKind::CommandPalette)
                    || !host.model.command_palette.composing
                {
                    return;
                }
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.command_query = query;
                    host.model.command_palette.offset = 0;
                    host.model.command_palette.selected = 0;
                    host.command_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                    cx.notify();
                });
                self.refresh_palette(cx);
            }
            DialogsAction::CommandHover(index) => self.dialogs_host.update(cx, |host, cx| {
                if index < host.model.command_palette.rows.len()
                    && host.model.command_palette.selected != index
                {
                    host.model.command_palette.selected = index;
                    cx.notify();
                }
            }),
            DialogsAction::CommandKey(key) => {
                let model = &self.dialogs_host.read(cx).model.command_palette;
                if model.busy || model.composing {
                    return;
                }
                if key == "enter" {
                    if let Some(row) = self
                        .dialogs_host
                        .read(cx)
                        .model
                        .command_palette
                        .rows
                        .get(self.dialogs_host.read(cx).model.command_palette.selected)
                        .cloned()
                    {
                        self.execute_palette(&row.id, cx);
                    }
                } else {
                    self.dialogs_host.update(cx, |host, cx| {
                        twilight_pages::command_palette::move_selection(
                            &mut host.model.command_palette,
                            if key == "up" { -1 } else { 1 },
                        );
                        host.command_scroll.scroll_to_item(
                            host.model.command_palette.selected,
                            gpui::ScrollStrategy::Nearest,
                        );
                        cx.notify();
                    });
                }
            }
            DialogsAction::CommandPage(delta) => {
                let model = &self.dialogs_host.read(cx).model.command_palette;
                if model.busy
                    || model.composing
                    || model.loading
                    || delta > 0 && !model.has_more
                    || delta < 0 && model.offset == 0
                {
                    return;
                }
                self.dialogs_host.update(cx, |host, _| {
                    let m = &mut host.model.command_palette;
                    m.offset = m.offset.saturating_add_signed(delta * 20);
                    m.selected = 0;
                    m.focus_revision += 1;
                });
                self.search_palette(cx);
            }
            DialogsAction::CommandRetry => {
                if self.dialogs_host.read(cx).model.command_palette.composing {
                    return;
                }
                self.load_palette_playlists(cx);
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.command_palette.focus_revision += 1;
                    cx.notify();
                });
                let failed = self
                    .dialogs_host
                    .read(cx)
                    .model
                    .command_palette
                    .failed
                    .clone();
                if let Some(id) = failed {
                    self.execute_palette(&id, cx);
                } else {
                    self.search_palette(cx);
                }
            }
            DialogsAction::ExecuteCommand(cmd_id) => self.execute_palette(&cmd_id, cx),
            _ => {}
        }
    }

    pub(super) fn confirm_window_modal(&mut self, kind: DialogKind, cx: &mut Context<Self>) {
        let dm = self.dialogs_host.read(cx).model.clone();
                if kind == DialogKind::NavigationPages {
                    if dm.active_dialog != Some(kind) || dm.navigation_editor.pending {
                        return;
                    }
                    let Some(runtime) = self.runtime.clone() else {
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.navigation_editor.error = "设置服务尚未就绪".into();
                            cx.notify();
                        });
                        return;
                    };
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.navigation_editor.pending = true;
                        host.model.navigation_editor.error.clear();
                        cx.notify();
                    });
                    let queue = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let result = tokio::task::spawn_blocking(move || {
                            crate::navigation_projection::save(
                                runtime.app(),
                                dm.navigation_editor.draft,
                            )
                        })
                        .await
                        .map_err(|error| error.to_string())
                        .and_then(|result| result.map_err(|error| error.to_string()));
                        push_event(&queue, AppEvent::NavigationSaved(result));
                    })
                    .detach();
                    return;
                }
                if kind == DialogKind::QueueSavePlaylist && !self.is_tour_mode {
                    self.confirm_queue_save_playlist_modal(cx);
                    return;
                }
        let _ = dm;
    }
}

#[cfg(test)]
mod live_mini_snapshot_tests {
    use super::*;
    use twilight_core::{
        PlaybackOrderMode, TwilightRuntimeConfig, twilight_db::queue::QueueInsertItem,
    };

    #[test]
    fn live_mini_snapshot_marks_radio_as_live_even_with_finite_duration() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
        let rt = TwilightRuntime::new(cfg).unwrap();
        let snap_json = serde_json::json!({
            "title": "Coast Loopback",
            "artist": "Radio",
            "source": "radio",
            "radioStationId": "coast",
            "duration": 24.0
        })
        .to_string();
        rt.app()
            .playback()
            .load_tracks(
                &[QueueInsertItem {
                    track_id: "radio:coast".into(),
                    snapshot_json: Some(snap_json),
                }],
                0,
                PlaybackOrderMode::Sequential,
                "radio",
                false,
            )
            .unwrap();

        let mini_live = live_mini_snapshot(&rt);
        assert!(mini_live.is_live);
        assert_eq!(mini_live.duration, 24.0);
        assert_eq!(mini_live.track.as_ref().unwrap().title, "Coast Loopback");
        assert_eq!(mini_live.track.as_ref().unwrap().artist, "Radio");

        let local_json = serde_json::json!({
            "title": "OnDemand Song",
            "artist": "Artist",
            "source": "local",
            "duration": 26.0
        })
        .to_string();
        rt.app()
            .playback()
            .load_tracks(
                &[QueueInsertItem {
                    track_id: "local:song".into(),
                    snapshot_json: Some(local_json),
                }],
                0,
                PlaybackOrderMode::Sequential,
                "local",
                false,
            )
            .unwrap();
        let mini_local = live_mini_snapshot(&rt);
        assert!(!mini_local.is_live);
        assert_eq!(mini_local.duration, 26.0);

        rt.app().prepare_shutdown().unwrap();
    }

    #[test]
    fn companion_projection_retains_provider_tags_loading_rate_and_language() {
        let dir = tempfile::tempdir().unwrap();
        let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
        rt.app().update_settings(|s| s.language = twilight_core::LanguagePreference::EnUs).unwrap();
        rt.app().playback().load_tracks(
            &[QueueInsertItem {
                track_id: "podcast:episode-17".into(),
                snapshot_json: Some(serde_json::json!({
                    "title":"Night Listening", "artist":"Echo Radio", "album":"Sessions",
                    "albumArtist":"Echo Quartet", "trackNumber":17, "duration":900.,
                    "source":"podcast", "format":"FLAC", "sampleRate":96000, "bitDepth":24
                }).to_string()),
            }], 0, PlaybackOrderMode::Sequential, "podcast", false,
        ).unwrap();
        let mut state = rt.app().playback().snapshot();
        state.clock.position = 30.;
        state.clock.rate = 1.75;
        state.clock.state = PlaybackTransportState::Loading;
        let loading = mini_snapshot_from_state(&rt, &state, 1000);
        assert!(loading.is_loading);
        assert!(!loading.is_playing);
        assert!(!loading.is_live);
        assert_eq!(loading.playback_rate, 1.75);
        assert_eq!(loading.locale, twilight_core::AppLocale::EnUs);
        assert_eq!(loading.estimate_playback_time(3000, 1000), 30.);
        let track = loading.track.as_ref().unwrap();
        assert_eq!((&*track.title, &*track.artist, &*track.album, &*track.album_artist),
            ("Night Listening", "Echo Radio", "Sessions", "Echo Quartet"));
        assert_eq!(track.track_number, 17);
        assert_eq!(track.format.as_deref(), Some("FLAC"));
        assert_eq!((track.sample_rate, track.bit_depth), (Some(96000), Some(24)));
        state.clock.state = PlaybackTransportState::Playing;
        let playing = mini_snapshot_from_state(&rt, &state, 1000);
        assert!(!playing.is_loading);
        assert!(playing.is_playing);
        assert_eq!(playing.estimate_playback_time(1125, 1000), 30.21875);
        assert_eq!(playing.estimate_playback_time(3000, 1000), 30.4375);
        rt.app().prepare_shutdown().unwrap();
    }
}
