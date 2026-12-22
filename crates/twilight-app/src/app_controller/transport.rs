use super::*;

impl TwilightDesktopApp {
    fn cast_gesture(&self, cmd: twilight_core::hub::CastTransportCommand) -> bool {
        let Some(rt) = self.runtime.as_ref() else {
            return false;
        };
        let events = self.event_queue.clone();
        rt.submit_managed_cast(cmd, move |result| {
            push_event(
                &events,
                AppEvent::ReceiverTransportChanged(result.map_err(|e| e.to_string())),
            )
        })
    }

    pub(super) fn submit_audio_command(&mut self, command: AudioCommand, cx: &mut Context<Self>) {
        if self.audio_presentation_suspended {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let Some(context) = cx.try_global::<SessionContext>() else {
            return;
        };
        let shell = &self.shell.read(cx).model;
        let restore = self
            .muted_restore_volume
            .unwrap_or(twilight_core::DEFAULT_SOFTWARE_VOLUME);
        let pending = self.audio_commands.submit(
            &self.audio_lane,
            runtime,
            self.event_queue.clone(),
            context.audio_command_errors(),
            cx,
            command,
            audio_commands::Displayed {
                occurrence: shell.queue.selected_entry_id.clone(),
                playing: shell.playback.is_playing,
                volume: f64::from(shell.playback.volume),
                restore_volume: restore,
            },
        );
        match pending {
            Some(audio_commands::Intent::Playing(playing)) => {
                self.project_playing_intent(playing, cx)
            }
            Some(audio_commands::Intent::Position(position)) => {
                self.project_seek_intent(position, cx)
            }
            Some(audio_commands::Intent::Volume(volume)) => self.project_volume_intent(volume, cx),
            None => {}
        }
    }

    pub(crate) fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        if self.cast_gesture(twilight_core::hub::CastTransportCommand::Toggle) {
            return;
        }
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::TogglePlay, cx);
            return;
        }
        let next = !self.shell.read(cx).model.playback.is_playing;
        self.set_playing(next, cx);
    }

    pub(crate) fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        use twilight_core::hub::CastTransportCommand as Cast;
        if self.cast_gesture(if playing { Cast::Play } else { Cast::Pause }) {
            return;
        }
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::SetPlaying(playing), cx);
            return;
        } else if !self.is_tour_mode {
            self.report_error("播放服务尚未就绪".into(), cx);
            return;
        }
        self.project_playing_intent(playing, cx);
        self.sync_secondary_windows(cx);
    }

    fn project_playing_intent(&mut self, playing: bool, cx: &mut Context<Self>) {
        let immersive = self.shell.read(cx).model.window.immersive;
        self.shell.update(cx, |shell, cx| {
            shell.model.playback.is_playing = playing;
            shell.model.playback.is_buffering = false;
            cx.notify();
        });
        self.sync_home_playback(cx);
        self.playing_music.update(cx, |page, cx| {
            if page.model.is_playing && !playing {
                page.pause_instrument();
            }
            page.model.is_playing = playing;
            if immersive {
                cx.notify();
            }
        });
    }

    pub(crate) fn step_track(&mut self, delta: isize, cx: &mut Context<Self>) {
        use twilight_core::hub::CastTransportCommand as Cast;
        if self.cast_gesture(if delta > 0 {
            Cast::Next(true)
        } else {
            Cast::Previous(true)
        }) {
            return;
        }
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::Step { next: delta > 0 }, cx);
            return;
        }
        let len = self.shell.read(cx).model.queue.rows.len();
        if len == 0 {
            return;
        }
        let next = ((self.active_track_index as isize + delta).rem_euclid(len as isize)) as usize;
        self.activate_track_index(next, cx);
    }

    pub(crate) fn activate_track_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        let shell = &self.shell.read(cx).model;
        let Some(row) = shell.queue.rows.get(idx) else {
            return;
        };
        self.active_track_index = idx;
        if self.runtime.is_some() {
            let mode = match shell.playback.play_mode {
                PlayModeKind::Sequential => PlaybackOrderMode::Sequential,
                PlayModeKind::ListLoop => PlaybackOrderMode::ListLoop,
                PlayModeKind::RepeatOne => PlaybackOrderMode::Repeat,
                PlayModeKind::Shuffle => PlaybackOrderMode::Shuffle,
                PlayModeKind::Heart => PlaybackOrderMode::Heart,
            };
            let items = shell
                .queue
                .rows
                .iter()
                .map(|row| QueueInsertItem {
                    track_id: row.track_id.clone(),
                    snapshot_json: None,
                })
                .collect();
            self.submit_audio_command(
                AudioCommand::LoadTracks {
                    items,
                    index: idx,
                    mode,
                },
                cx,
            );
            return;
        }
        let row = row.clone();
        // Disconnected screenshot tour: no files or database are read.
        let meta = self
            .local_pages
            .read(cx)
            .model
            .tracks
            .iter()
            .find(|t| t.id == row.track_id)
            .cloned();
        let album = meta.as_ref().map(|t| t.album.clone()).unwrap_or_default();
        let duration_sec = meta
            .as_ref()
            .map(|t| t.duration_sec.max(1.0))
            .unwrap_or(180.0);
        let format_badge = meta
            .as_ref()
            .map(|t| t.format_badge.clone())
            .unwrap_or_else(|| "FLAC · 96k/24b".into());

        self.local_pages.update(cx, |lp, _| {
            lp.model.active_track_id = Some(row.track_id.clone());
        });
        self.shell.update(cx, |sh, _| {
            sh.model.playback.track_id = Some(row.track_id.clone());
            sh.model.playback.title = row.title.clone();
            sh.model.playback.artist = row.artist.clone();
            sh.model.playback.album = album.clone();
            sh.model.playback.cover_url = row.cover_url.clone();
            sh.model.playback.duration_sec = duration_sec;
            sh.model.playback.position_sec = 0.0;
            sh.model.playback.is_live = false;
            sh.model.playback.is_playing = true;
            sh.model.queue.current_index = Some(idx);
            sh.model.queue.selected_entry_id = Some(row.queue_entry_id.clone());
        });
        if let Ok(mut g) = self.shared.lock() {
            if let Some(z) = g.zones.zones.iter_mut().find(|z| z.kind == ZoneKind::Local) {
                z.playing = true;
                z.track_title = Some(row.title.clone());
                z.track_artist = Some(row.artist.clone());
                z.cover_url = row.cover_url.clone();
            }
        }
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.track_title = row.title.clone();
            m.track_artist = row.artist.clone();
            m.track_album = album;
            m.cover_url = row.cover_url.clone();
            m.quality_badge = format_badge;
            m.duration_sec = duration_sec;
            m.position_sec = 0.0;
            m.is_playing = true;
            pm.update_model(m, true);
        });
        self.sync_secondary_windows(cx);
    }

    pub(crate) fn seek_ratio(&mut self, ratio: f64, cx: &mut Context<Self>) {
        let playback = &self.shell.read(cx).model.playback;
        if !ratio.is_finite()
            || playback.is_live
            || !playback.duration_sec.is_finite()
            || playback.duration_sec <= 0.
        {
            return;
        }
        let dur = playback.duration_sec;
        self.seek_seconds(ratio.clamp(0.0, 1.0) * dur, cx);
    }

    /// The standalone mini accepts absolute seeks independently of the main LIVE rail.
    pub(crate) fn seek_seconds(&mut self, value: f64, cx: &mut Context<Self>) {
        if !value.is_finite() {
            return;
        }
        let duration = self.shell.read(cx).model.playback.duration_sec;
        let pos = if duration.is_finite() && duration > 0. {
            value.clamp(0., duration)
        } else {
            value.max(0.)
        };
        if self.cast_gesture(twilight_core::hub::CastTransportCommand::Seek(pos)) {
            return;
        }
        if self.runtime.is_some() {
            let occurrence = self.shell.read(cx).model.queue.selected_entry_id.clone();
            if let Some(occurrence) = occurrence {
                self.submit_audio_command(
                    AudioCommand::Seek {
                        occurrence,
                        position: pos,
                    },
                    cx,
                );
            }
            return;
        }
        self.project_seek_intent(pos, cx);
        self.sync_secondary_windows(cx);
    }

    fn project_seek_intent(&mut self, position: f64, cx: &mut Context<Self>) {
        let immersive = self.shell.read(cx).model.window.immersive;
        self.shell.update(cx, |shell, cx| {
            shell.model.playback.position_sec = position;
            cx.notify();
        });
        self.sync_home_playback(cx);
        self.playing_music.update(cx, |page, cx| {
            page.preview_seek(position);
            if immersive {
                cx.notify();
            }
        });
    }

    pub(crate) fn set_volume(&mut self, vol: f64, cx: &mut Context<Self>) {
        let requested = if vol.is_nan() {
            0.
        } else {
            vol.clamp(0.0, 1.0)
        };
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::SetVolume(requested), cx);
        } else {
            self.project_volume_intent(requested, cx);
            self.sync_secondary_windows(cx);
        }
    }

    pub(crate) fn toggle_user_mute(&mut self, cx: &mut Context<Self>) {
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::ToggleMute, cx);
        } else {
            let restore = self
                .muted_restore_volume
                .unwrap_or(twilight_core::DEFAULT_SOFTWARE_VOLUME)
                .max(0.01);
            let volume = if self.shell.read(cx).model.playback.volume > 0. {
                0.
            } else {
                restore
            };
            self.project_volume_intent(volume, cx);
            self.sync_secondary_windows(cx);
        }
    }

    fn project_volume_intent(&mut self, v: f64, cx: &mut Context<Self>) {
        if v > 0. {
            self.muted_restore_volume = Some(v);
        }
        self.shell.update(cx, |sh, cx| {
            sh.model.playback.volume = v as f32;
            sh.model.playback.muted = v <= 0.0001;
            cx.notify();
        });
        self.playing_music.update(cx, |page, cx| {
            (page.stage.volume, page.stage.muted) = (v, v <= 0.0001);
            if page.shows_apple_page() {
                cx.notify();
            }
        });
    }

    pub(crate) fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let liked = if let Some(runtime) = &self.runtime {
            let Some(id) = self.playing_lyrics.occurrence.clone() else {
                return;
            };
            let (rt, queue) = (runtime.clone(), self.event_queue.clone());
            gpui_tokio::Tokio::spawn(cx, async move {
                if let Err(e) = rt.toggle_playing_favorite(id).await {
                    push_event(&queue, AppEvent::RuntimeError(e.to_string()));
                }
            })
            .detach();
            return;
        } else if self.is_tour_mode {
            !self.shell.read(cx).model.playback.is_favorite
        } else {
            return;
        };
        self.shell
            .update(cx, |sh, _| sh.model.playback.is_favorite = liked);
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.is_favorite = liked;
            pm.update_model(m, false);
        });
        self.sync_secondary_windows(cx);
    }

    pub(crate) fn cycle_play_mode(&mut self, cx: &mut Context<Self>) {
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::CyclePlayMode, cx);
            return;
        }
        self.shell.update(cx, |sh, _| {
            sh.model.playback.play_mode = match sh.model.playback.play_mode {
                PlayModeKind::Sequential => PlayModeKind::ListLoop,
                PlayModeKind::ListLoop => PlayModeKind::RepeatOne,
                PlayModeKind::RepeatOne => PlayModeKind::Shuffle,
                PlayModeKind::Shuffle => PlayModeKind::Heart,
                PlayModeKind::Heart => PlayModeKind::Sequential,
            };
        });
        self.sync_secondary_windows(cx);
    }

    pub(crate) fn suspend_audio_presentation(&mut self) -> Vec<tokio::task::JoinHandle<()>> {
        self.audio_presentation_suspended = true;
        self.spectrum_lease_active = false;
        self.audio_lane.discard_window_work();
        self.audio_commands.stop();
        if let Some(queue_id) = self.audio_commands.take_queue_edit() {
            push_event(
                &self.event_queue,
                AppEvent::QueueRowEdited {
                    queue_id,
                    result: Ok(()),
                },
            );
        }
        self.audio_presentation
            .take()
            .map(|audio| audio.stop())
            .into_iter()
            .chain(self.dsp_domain.stop_polling())
            .collect()
    }

    pub(crate) fn resume_audio_presentation(&mut self) {
        self.audio_presentation_suspended = false;
    }
}
