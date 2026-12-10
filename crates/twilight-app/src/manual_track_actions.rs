use super::*;
use serde_json::Value;
use twilight_core::twilight_db::library;

impl TwilightDesktopApp {
    fn manual_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.local_pages.update(cx, |p, cx| {
            p.model.maintenance.playlist_action_notice = Some(message);
            cx.notify();
        });
    }
    pub(super) fn manual_track_command(
        &mut self,
        cmd: &str,
        captured: &Arc<Captured>,
        cx: &mut Context<Self>,
    ) -> bool {
        if cmd == "appearance" {
            if let Ok(mut state) = self.shared.lock() {
                state.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                state.appearance_workspace.studio_domain =
                    twilight_ui::workspaces::appearance_workspace::ThemeStudioDomain::Library;
                state.appearance_workspace.camera.restore_2d();
            }
            self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            return true;
        }
        if !matches!(
            cmd,
            "rematch"
                | "metadata-rematch"
                | "metadata-clear"
                | "info"
                | "artist"
                | "album"
                | "movie"
        ) {
            return false;
        }
        if captured.members.tracks.len() != 1 {
            return true;
        }
        let row = &captured.members.tracks[0];
        let source = match captured.members.snapshots() {
            Ok(v) => v[0].clone(),
            Err(e) => {
                self.manual_notice(e.to_string(), cx);
                return true;
            }
        };
        if cmd == "info" {
            if let Some(track) = &row.track {
                self.load_track_info_dialog(&track.id, 0, cx);
            } else {
                self.manual_snapshot_info(&source, cx);
            }
            return true;
        }
        if cmd == "artist" || cmd == "album" {
            self.manual_track_collection(cmd, &source, row.track.as_ref(), cx);
            return true;
        }
        if cmd == "movie" {
            let id = row
                .track
                .as_ref()
                .map_or_else(|| row.item.track_id.clone(), |t| t.id.clone());
            if matches!(row.item.source.as_str(), "radio" | "podcast") {
                return true;
            }
            self.movie.request_cinema(&id);
            if self.shell.read(cx).model.playback.track_id.as_deref() == Some(&id) {
                if !self.shell.read(cx).model.playback.is_playing {
                    self.toggle_play_pause(cx);
                }
            } else if let Some(view) = self.playlist_view.as_ref() {
                if let Some(index) = view
                    .entry_ids
                    .iter()
                    .position(|id| *id == row.item.entry_id)
                {
                    self.play_library_index(index, PlaybackOrderMode::Sequential, cx);
                } else {
                    self.movie.close();
                    self.manual_notice("歌曲已不在当前列表，请重新选择".into(), cx);
                    return true;
                }
            }
            self.set_playing_page_open(true, cx);
            return true;
        }
        if self.manual_members.running {
            return true;
        }
        let Some(service) = self.external_import.read(cx).service() else {
            return true;
        };
        let version = row.track.as_ref().map(|t| t.version);
        if cmd != "rematch" && version.is_none() {
            self.manual_notice("此曲目已不在曲库中".into(), cx);
            return true;
        }
        let title = source["title"].as_str().unwrap_or("当前曲目").to_owned();
        self.manual_notice(
            if cmd == "rematch" {
                format!("正在重新匹配 {title}")
            } else if cmd == "metadata-clear" {
                "正在取消流媒体匹配".into()
            } else {
                format!("正在匹配 {title} 的流媒体元数据")
            },
            cx,
        );
        let id = row
            .track
            .as_ref()
            .map_or_else(|| row.item.track_id.clone(), |t| t.id.clone());
        let playlist = captured.members.playlist_id.clone();
        let revision = captured.members.playlists_revision;
        let command = cmd.to_owned();
        self.manual_members.running = true;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let cancel = Arc::default();
            match command.as_str() {
                "rematch" => service
                    .rematch_source(revision, source, cancel)
                    .await
                    .map(|v| {
                        v.map_or_else(
                            || "未找到可替换的音源".into(),
                            |title| format!("已重新匹配到 {title}"),
                        )
                    }),
                "metadata-clear" => service
                    .clear_metadata_match(id, version.unwrap(), cancel)
                    .await
                    .map(|_| "已取消流媒体匹配".into()),
                _ => service
                    .rematch_metadata(id, version.unwrap(), cancel)
                    .await
                    .map(|v| {
                        v.map_or_else(
                            || "未找到可匹配的流媒体元数据".into(),
                            |title| format!("已匹配 {title}"),
                        )
                    }),
            }
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                s.manual_members.running = false;
                if s.playlist_view
                    .as_ref()
                    .is_some_and(|v| v.playlist.id == playlist)
                {
                    match result {
                        Ok(message) => {
                            s.manual_notice(message, cx);
                            s.refresh_library_view(cx);
                            s.refresh_playlist_shelf(cx);
                        }
                        Err(error) => s.manual_notice(error, cx),
                    }
                }
            });
        })
        .detach();
        true
    }

    fn manual_snapshot_info(&mut self, track: &Value, cx: &mut Context<Self>) {
        use twilight_pages::dialogs::{TrackTagEditorModel, track_info::TrackInfoDialogModel};
        let text = |key: &str| track[key].as_str().unwrap_or("").to_owned();
        let id = text("id");
        let provider = text("source");
        let label = self
            .local_pages
            .read(cx)
            .aggregate_source_labels
            .get(&provider)
            .cloned()
            .unwrap_or(provider.clone());
        let editor = TrackTagEditorModel {
            track_id: id.clone(),
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            album_artist: text("albumArtist"),
            genre: text("genre"),
            codec_summary: text("format"),
            sample_rate_hz: track["sampleRate"].as_u64().unwrap_or(0) as u32,
            bit_depth: track["bitDepth"].as_u64().unwrap_or(0) as u16,
            ..Default::default()
        };
        let recording = self
            .runtime
            .as_ref()
            .map(|rt| {
                twilight_core::recording_editor::RecordingEditor::open(
                    rt.app().db(),
                    &provider,
                    &id,
                )
            })
            .unwrap_or_default();
        let cover = self.runtime.as_ref().and_then(|rt| {
            track["cover"]
                .as_str()
                .or_else(|| track["coverSource"].as_str())
                .and_then(|v| rt.artwork().grant(v))
        });
        let info = TrackInfoDialogModel {
            version_source_key: twilight_core::twilight_db::playlist_migration::source_key(track)
                .ok(),
            recording,
            duration_ms: (track["duration"].as_f64().unwrap_or(0.).max(0.) * 1000.).round() as u64,
            bitrate_kbps: track["bitrate"].as_u64().unwrap_or(0) as u32,
            file_size_bytes: track["size"].as_u64().unwrap_or(0),
            cover_url: cover,
            identity_summary: format!("歌单曲目来源：{label}"),
            version_count: 1,
            ..Default::default()
        };
        self.dialogs_host.update(cx, |h, cx| {
            h.model.track_editor = editor;
            h.model.track_info = info;
            h.model.active_dialog = Some(DialogKind::TrackInfo);
            cx.notify();
        });
        self.sync_recording_personal(cx);
        self.open_track_metadata(cx);
    }

    fn manual_track_collection(
        &mut self,
        kind: &str,
        track: &Value,
        local: Option<&library::TrackRecord>,
        cx: &mut Context<Self>,
    ) {
        if local.is_none() && track["source"].as_str().is_some_and(|s|!matches!(s,""|"local"|"network"|"playlist-import")) {
            self.open_table_attribute(track.clone(),kind=="album",cx);
            return;
        }
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        if kind == "album" {
            if let Some(row) = local.filter(|t| !t.album.trim().is_empty()) {
                self.handle_local_action(LocalPagesAction::OpenAlbum(row.album_key.clone()), cx);
            } else if track["album"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
            {
                self.manual_notice("此歌曲已不在曲库中，请刷新后重试".into(), cx);
            }
            return;
        }
        let name = track["artist"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            return;
        }
        let result = rt.app().db().read(|c| {
            let mut q = c.prepare_cached(
                "SELECT artist_key FROM artists WHERE name=?1 ORDER BY rowid LIMIT 1",
            )?;
            Ok(q.query_map([name], |r| r.get::<_, String>(0))?
                .next()
                .transpose()?)
        });
        match result {
            Ok(Some(id)) => self.handle_local_action(LocalPagesAction::OpenArtist(id), cx),
            Ok(None) => {
                // A local artist without a surviving member can still have a library profile.
                let previous = self.current_history_entry(cx);
                let name = name.to_owned();
                self.navigate_page_root("artists", false, cx);
                self.local_pages.update(cx, |p, cx| {
                    p.model.selected_artist =
                        Some(twilight_pages::local_pages::ArtistProfileModel {
                            id: format!(
                                "artist:{}",
                                twilight_core::twilight_db::search::normalize_search_text(&name)
                            ),
                            name,
                            album_count: 0,
                            track_count: 0,
                            aliases: vec![],
                            cover_url: None,
                            bio: String::new(),
                        });
                    p.model.route = LocalPageRoute::SongList;
                    p.model.detail_section = LibraryDetailSection::ArtistDetail;
                    p.model.search_query.clear();
                    cx.notify();
                });
                self.history_back.push(previous);
                self.history_forward.clear();
                self.refresh_library_view(cx);
                self.sync_shell_chrome(cx);
            }
            Err(e) => self.manual_notice(e.to_string(), cx),
        }
    }
}
