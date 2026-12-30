use super::*;

struct TwilightRuntimeHostServices {
    official_sign_in: Option<OfficialSignIn>,
    app: Arc<AppCore>,
    experience_host: Arc<DeclarativeExperienceHost>,
}

pub(super) fn create(
    app: Arc<AppCore>,
    official_sign_in: Option<OfficialSignIn>,
    experience_host: Arc<DeclarativeExperienceHost>,
) -> Arc<dyn HostServices> {
    Arc::new(TwilightRuntimeHostServices {
        app,
        official_sign_in,
        experience_host,
    })
}

impl HostServices for TwilightRuntimeHostServices {
    fn decoder_library_roots(&self) -> Vec<PathBuf> {
        self.app.settings().shared_snapshot().library_folders.iter().map(PathBuf::from).collect()
    }

    fn official_ncm_login(
        &self,
        cancel: tokio::sync::oneshot::Receiver<()>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<String>> {
        let host = self.official_sign_in;
        let locale = self.app.resolved_locale();
        Box::pin(async move {
            let start = host.ok_or_else(|| {
                twilight_plugins::PluginError::Runtime(
                    crate::i18n::pick(locale, "请使用二维码登录", "Please sign in with QR code")
                        .into(),
                )
            })?;
            start(cancel)
                .await
                .map_err(twilight_plugins::PluginError::Runtime)
        })
    }
    fn player_get_state(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async { Ok(build_player_state_json(&self.app.playback().snapshot())) })
    }

    fn player_play(
        &self,
        track: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let res = if let Some(track_val) = track {
                play_track_value_on_app(&self.app, &track_val)
            } else {
                self.app.playback().play()
            };
            res.map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_pause(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .pause()
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_next(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .next(true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_previous(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .previous(true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_seek(
        &self,
        position_ms: u64,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .seek(position_ms as f64 / 1_000.0)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_set_volume(
        &self,
        volume: f64,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .set_volume(volume)
                .map(|vol| json!({ "volume": vol }))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_toggle_pause(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let snap = self.app.playback().snapshot();
            let res = if snap.clock.state == PlaybackTransportState::Playing {
                self.app.playback().pause()
            } else {
                self.app.playback().play()
            };
            res.map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_stop(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .stop()
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_play_tracks(
        &self,
        ids: Vec<String>,
        start_index: Option<usize>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut items = Vec::with_capacity(ids.len());
            for id in &ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), id) {
                    items.push(QueueInsertItem {
                        track_id: rec.id,
                        snapshot_json: None,
                    });
                }
            }
            if items.is_empty() {
                return Err(PluginError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "未找到可播放的本地曲目 ID",
                        "No playable local track IDs found",
                    )
                    .into(),
                ));
            }
            let idx = start_index.unwrap_or(0).min(items.len().saturating_sub(1));
            let mode = self.app.playback().snapshot().play_mode;
            self.app
                .playback()
                .load_tracks(&items, idx, mode, "plugin", true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_set_play_mode(
        &self,
        mode: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let parsed = match mode.as_str() {
                "listLoop" | "list_loop" | "loop" => PlaybackOrderMode::ListLoop,
                "repeat" | "singleLoop" | "single_loop" => PlaybackOrderMode::Repeat,
                "shuffle" => PlaybackOrderMode::Shuffle,
                _ => PlaybackOrderMode::Sequential,
            };
            self.app
                .playback()
                .set_play_mode(parsed)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn library_get_tracks(
        &self,
        query: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let offset = query
                .as_ref()
                .and_then(|v| v.get("offset"))
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let limit = query
                .as_ref()
                .and_then(|v| v.get("limit"))
                .and_then(Value::as_u64)
                .unwrap_or(100)
                .clamp(1, 500) as usize;
            let search = query
                .as_ref()
                .and_then(|v| v.get("search"))
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let q = LibraryQuery {
                search,
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(self.app.db(), &q)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            let page = LibraryPagedReader::default()
                .hydrate_window(self.app.db(), &snap, offset, limit)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&page.items).map_err(Into::into)
        })
    }

    fn library_get_tracks_by_ids(
        &self,
        ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), &id) {
                    out.push(rec);
                }
            }
            serde_json::to_value(&out).map_err(Into::into)
        })
    }

    fn library_patch_tracks(
        &self,
        patches: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let arr = patches.as_array().cloned().unwrap_or_default();
            let mut updated = Vec::new();
            for item in arr {
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let expected_version = item.get("expectedVersion").and_then(Value::as_i64);
                let p = item.get("patch").and_then(Value::as_object);
                let track_patch = TrackPatch {
                    expected_version,
                    title: p
                        .and_then(|o| o.get("title"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    artist: p
                        .and_then(|o| o.get("artist"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    album: p
                        .and_then(|o| o.get("album"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    album_artist: p
                        .and_then(|o| o.get("albumArtist"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    genre: p
                        .and_then(|o| o.get("genre"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    composer: p
                        .and_then(|o| o.get("composer"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    year: p.and_then(|o| o.get("year")).map(|v| v.as_i64()),
                    ..TrackPatch::default()
                };
                let rec = patch_track(self.app.db(), id, &track_patch)
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                updated.push(rec);
            }
            serde_json::to_value(&updated).map_err(Into::into)
        })
    }

    fn library_get_cover(
        &self,
        track_id: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Option<String>>> {
        Box::pin(async move {
            let Ok(Some(rec)) = get_track_by_id(self.app.db(), &track_id) else {
                return Ok(None);
            };
            let Some(cover_ref) = rec.cover_ref else {
                return Ok(None);
            };
            if cover_ref.starts_with("data:") {
                return Ok(Some(cover_ref));
            }
            let cover_path = self.app.paths().cover_cache_dir.join(&cover_ref);
            let target = if cover_path.is_file() {
                cover_path
            } else {
                PathBuf::from(&cover_ref)
            };
            if target.is_file()
                && let Ok(bytes) = std::fs::read(&target)
            {
                use base64::Engine as _;
                let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                    "image/png"
                } else if bytes.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else {
                    "image/webp"
                };
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                return Ok(Some(format!("data:{mime};base64,{b64}")));
            }
            Ok(None)
        })
    }

    fn library_search(
        &self,
        keyword: String,
        limit: Option<usize>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let capped = limit.unwrap_or(50).clamp(1, 500);
            let q = LibraryQuery {
                search: Some(keyword),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(self.app.db(), &q)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            let page = LibraryPagedReader::default()
                .hydrate_window(self.app.db(), &snap, 0, capped)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&page.items).map_err(Into::into)
        })
    }

    fn library_get_playlists(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            let pls =
                list_playlists(self.app.db()).map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&pls).map_err(Into::into)
        })
    }

    fn library_create_playlist(
        &self,
        name: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 80 {
                return Err(PluginError::InvalidInput(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "歌单名称长度须在 1..=80 个字符之间",
                        "Playlist name length must be between 1 and 80 characters",
                    )
                    .into(),
                ));
            }
            let id = format!("pl-plugin-{}", uuid::Uuid::new_v4());
            upsert_playlist(
                self.app.db(),
                &id,
                trimmed,
                "manual",
                "",
                None,
                false,
                None,
                None,
                &[],
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "id": id, "name": trimmed, "kind": "manual", "trackCount": 0 }))
        })
    }

    fn library_add_tracks_to_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut tracks = Vec::new();
            for tid in &track_ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), tid) {
                    tracks.push(rec);
                }
            }
            let (pid, added) =
                append_tracks_to_manual_playlist(self.app.db(), Some(&playlist_id), "", &tracks)
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "playlistId": pid, "added": added }))
        })
    }

    fn library_remove_tracks_from_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut tracks = Vec::new();
            for tid in &track_ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), tid) {
                    tracks.push(rec);
                }
            }
            let removed = remove_tracks_from_manual_playlist(self.app.db(), &playlist_id, &tracks)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "playlistId": playlist_id, "removed": removed }))
        })
    }

    fn library_import_playlists(
        &self,
        request: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        let db = self.app.db().clone();
        Box::pin(async move {
            twilight_db::plugin_playlist_import::normalize_request(&request)
                .map_err(|error| PluginError::InvalidInput(error.to_string()))?;
            let result = tokio::task::spawn_blocking(move || {
                twilight_db::plugin_playlist_import::import(&db, &request)
            })
            .await
            .map_err(|error| PluginError::Runtime(error.to_string()))
            .and_then(|result| result.map_err(|error| PluginError::Runtime(error.to_string())));
            let results = match result {
                Ok(results) => results,
                Err(error) => {
                    self.experience_host.push_notification(OverlayNotification {
                        kind: "error".into(),
                        message: format!("插件导入歌单失败：{error}"),
                        duration_ms: Some(10_000),
                    });
                    return Err(error);
                }
            };
            let matched = results
                .iter()
                .map(|item| item.imported_count)
                .sum::<usize>();
            let unresolved = results
                .iter()
                .map(|item| item.unresolved_entries)
                .sum::<usize>();
            let count = results.len();
            self.experience_host.push_notification(OverlayNotification {
                kind: if matched > 0 { "success" } else { "warning" }.into(),
                message: if matched > 0 {
                    format!("已从 {count} 个歌单导入 {matched} 首到本地歌单")
                        + &if unresolved > 0 {
                            format!("，{unresolved} 首不在本地音乐库中")
                        } else {
                            String::new()
                        }
                } else {
                    format!("{count} 个歌单里的曲目都不在本地音乐库中，未导入任何歌曲")
                },
                duration_ms: Some(8_000),
            });
            Ok(json!({
                "importedPlaylists": results.len(),
                "matchedTracks": matched,
                "unresolvedEntries": unresolved,
                "results": results,
            }))
        })
    }

    fn app_settings_get(
        &self,
        key: Option<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let val = serde_json::to_value(self.app.settings().snapshot())?;
            if let Some(k) = key {
                Ok(val.get(&k).cloned().unwrap_or(Value::Null))
            } else {
                Ok(val)
            }
        })
    }

    fn app_settings_update(
        &self,
        patch: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let patch_obj = patch.as_object().cloned().ok_or_else(|| {
                PluginError::InvalidInput("appSettings.update expects an object patch".into())
            })?;
            let current = serde_json::to_value(self.app.settings().snapshot())?;
            let mut merged = current.as_object().cloned().unwrap_or_default();
            for (k, v) in patch_obj {
                merged.insert(k, v);
            }
            let next_settings: AppSettings = serde_json::from_value(Value::Object(merged))
                .map_err(|e| PluginError::InvalidInput(format!("invalid settings patch: {e}")))?;
            let saved = self
                .app
                .settings()
                .update(|s| *s = next_settings)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(saved).map_err(Into::into)
        })
    }

    fn clipboard_read_text(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<String>> {
        Box::pin(async { Ok(self.experience_host.read_clipboard()) })
    }

    fn clipboard_write_text(
        &self,
        text: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move { self.experience_host.write_clipboard(text) })
    }

    fn register_ui_contribution(
        &self,
        plugin_id: &str,
        contribution: TwilightUiContribution,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            self.experience_host
                .record_ui_contribution(&pid, contribution);
            Ok(())
        })
    }

    fn overlay_show(
        &self,
        plugin_id: &str,
        opts: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move { self.experience_host.set_overlay_visible(&pid, true, opts) })
    }

    fn overlay_hide(&self, plugin_id: &str) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move { self.experience_host.set_overlay_visible(&pid, false, None) })
    }

    fn overlay_configure(
        &self,
        plugin_id: &str,
        config: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        let pid = plugin_id.to_string();
        Box::pin(async move { self.experience_host.configure_overlay(&pid, &config) })
    }

    fn register_overlay_notification(
        &self,
        notif: OverlayNotification,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            self.experience_host.push_notification(notif);
            Ok(())
        })
    }

    fn push_experience_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
        schema: ExperienceUiSchema,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        let eid = experience_id.to_string();
        Box::pin(async move {
            self.experience_host.upsert_schema(&pid, &eid, schema);
            Ok(())
        })
    }

    fn emit_host_event(
        &self,
        plugin_id: &str,
        event: &str,
        payload: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        let ev = event.to_string();
        Box::pin(async move {
            self.experience_host.record_event(&pid, &ev, payload);
            Ok(())
        })
    }
}

fn play_track_value_on_app(
    app: &AppCore,
    track_val: &Value,
) -> CoreResult<PlaybackCoordinatorState> {
    if let Some(id) = track_val
        .get("id")
        .or_else(|| track_val.get("trackId"))
        .and_then(Value::as_str)
    {
        if get_track_by_id(app.db(), id)?.is_some() {
            return app.playback().enqueue_items(
                &[QueueInsertItem {
                    track_id: id.to_string(),
                    snapshot_json: None,
                }],
                true,
            );
        }
        return app.playback().enqueue_items(
            &[QueueInsertItem {
                track_id: id.to_string(),
                snapshot_json: Some(track_val.to_string()),
            }],
            true,
        );
    }
    app.playback().play()
}

fn build_player_state_json(state: &PlaybackCoordinatorState) -> Value {
    remote_bridge::build_player_state_json_v2(state, &ActiveAudioZone::Local)
}
