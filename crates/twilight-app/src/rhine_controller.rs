//! Installed Rhine uses a full-window GPUI entity and the application's existing services.
use super::wallpaper_movie::webview_experience as host;
use super::*;
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use twilight_core::{
    hub::rhine::PLUGIN_ID, twilight_plugins::TwilightPluginPermission as Permission,
};
use twilight_gpu_fx::rhine::CoverBitmap;
use twilight_pages::rhine::{
    LyricsStatus, Page, RhineAction, RhineLyrics, RhinePlayback, RhinePreferences, RhineView,
};
#[path="rhine_settings_files.rs"] mod settings_files;

#[derive(Default)]
pub(super) struct State {
    pub active: bool,
    pub view: Option<Entity<RhineView>>,
    pub package: Option<(String, PathBuf)>,
    epoch: u64,
    opening: bool,
    catalog_busy: bool,
    catalog_at: Option<Instant>,
    stamp: Option<(i64, i64)>,
    prefs: Value,
    covers: VecDeque<(String, String, u8)>,
    loaded: HashSet<String>,
    cover_busy: bool,
    selected_pending: HashSet<String>,
    writes: Arc<PreferenceWrites>,
    pub services: Arc<rhine_host_services::ServicesState>,
    pub queue: Arc<rhine_library_bridge::QueueState>,
    pub audio: Option<rhine_audio::Audio>,
    playback_cover: Option<(String, Option<String>)>,
    pub live: Arc<std::sync::atomic::AtomicBool>,
    pub focus_pending: bool,
    pub restore_focus: bool,
    pub host_panel: bool,
    pub manage_plugins: bool,
    pub console_focus: Option<gpui::FocusHandle>,
    pub return_focus: Option<gpui::FocusHandle>,
}
struct PreferenceWrites {
    pending: Mutex<Option<Value>>,
    busy: tokio::sync::watch::Sender<bool>,
}
impl Default for PreferenceWrites {
    fn default() -> Self {
        Self {
            pending: Mutex::new(None),
            busy: tokio::sync::watch::channel(false).0,
        }
    }
}
async fn prefs(rt: &TwilightRuntime) -> Result<Value, String> {
    let desc = rt
        .authorize_rhine(Permission::Settings)
        .await
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        host::read_experience_preferences(PLUGIN_ID, Some(&desc.paths.data_dir))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Disabling/removing an experience is an ordinary navigation change. Keep authorization
/// errors for actual requests, while the displayed session follows the live registration.
async fn session_package(rt: &TwilightRuntime) -> Option<(String, PathBuf)> {
    let descriptor = rt.plugin_manager().list_descriptors().await.into_iter().find(|d| {
        d.manifest.id == PLUGIN_ID && d.enabled
            && d.status != twilight_core::twilight_plugins::TwilightPluginStatus::Invalid
            && d.manifest.permissions.contains(&Permission::UiInject)
    })?;
    rt.plugin_manager().list_experiences().await.into_iter().any(|(id, experience)| {
        id == PLUGIN_ID && experience.id == twilight_core::hub::rhine::EXPERIENCE_ID
            && experience.entry.is_some()
    }).then_some((descriptor.manifest.version, descriptor.paths.version_root))
}
fn cover(rt: &TwilightRuntime, reference: &str, selected: bool) -> Option<CoverBitmap> {
    let resolver = CoverResolver::new(rt);
    let size = if selected {
        twilight_core::ArtworkSize::Scene
    } else {
        twilight_core::ArtworkSize::Grid
    };
    let uri = if reference.starts_with("cover://") {
        resolver.search_cover(reference)
    } else {
        resolver.display(reference, size).and_then(|v| {
            if v.starts_with("file:") || v.starts_with("data:") {
                Some(v)
            } else {
                resolver.resolve(Some(&v))
            }
        })
    }?;
    let max = if selected { 1024 } else { 256 };
    let pixels = crate::cover_accent::read(&uri)?
        .thumbnail(max, max)
        .to_rgba8();
    Some(CoverBitmap {
        revision: rt.artwork().revision(),
        pixels: Arc::new(pixels),
    })
}
impl TwilightDesktopApp {
    pub(super) fn open_native_rhine(&mut self, cx: &mut Context<Self>) {
        if self.rhine.active || self.rhine.opening {
            return;
        }
        if !self.request_appearance_transition(
            appearance_controller::AppearanceContinuation::Page {
                id: "rhine-archive".into(),
                load_root: true,
            },
            cx,
        ) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.report_error("应用服务尚未就绪".into(), cx);
            return;
        };
        self.rhine.epoch = self.rhine.epoch.wrapping_add(1);
        let epoch = self.rhine.epoch;
        self.rhine.opening = true;
        let mut writes = self.rhine.writes.busy.subscribe();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            while *writes.borrow_and_update() {
                writes.changed().await.map_err(|e| e.to_string())?;
            }
            let root = rt.rhine_package_root().await.map_err(|e| e.to_string())?;
            let package = session_package(&rt).await.ok_or("莱茵生命界面已不可用")?;
            let manage_plugins = rt.authorize_rhine(Permission::PluginsManage).await.is_ok();
            Ok::<_, String>((root, prefs(&rt).await?, package, manage_plugins))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.epoch != epoch {
                    return;
                }
                app.rhine.opening = false;
                match result {
                    Ok((root, value, package, manage_plugins)) => {
                        // Package loading may finish after the user entered the studio.
                        if !app.request_appearance_transition(
                            appearance_controller::AppearanceContinuation::Page {
                                id: "rhine-archive".into(),
                                load_root: true,
                            },
                            cx,
                        ) {
                            return;
                        }
                        let pref = RhinePreferences::from_experience(&value);
                        let output = if cfg!(feature = "visual-tests")
                            && std::env::var_os("TWILIGHT_GPUI_RHINE_AUDIO_PROBE").is_some()
                        {
                            rhine_audio::OutputMode::Probe
                        } else {
                            rhine_audio::OutputMode::Shared
                        };
                        match rhine_audio::Audio::new(root.clone(), output) {
                            Ok(audio) => app.rhine.audio = Some(audio),
                            Err(error) => app.report_error(error, cx),
                        }
                        let view = cx.new(|cx| RhineView::new(root, pref, cx));
                        cx.subscribe(&view, |app, _, action, cx| {
                            app.native_rhine_action(action.clone(), cx)
                        })
                        .detach();
                        app.rhine.prefs = value;
                        app.rhine.package = Some(package);
                        app.rhine.manage_plugins = manage_plugins;
                        app.rhine.view = Some(view);
                        app.rhine.active = true;
                        app.rhine.focus_pending = true;
                        app.rhine
                            .live
                            .store(true, std::sync::atomic::Ordering::Release);
                        app.close_accounts(cx);
                        app.close_experience_flyout(cx);
                        app.dismiss_track_context(cx);
                        if let Ok(mut g) = app.shared.lock() {
                            g.active_tool = None;
                            g.playing_page_open = false;
                        }
                        app.refresh_native_rhine(cx);
                        cx.notify();
                    }
                    Err(e) => app.report_error(format!("打开莱茵生命失败：{e}"), cx),
                }
            });
        })
        .detach();
    }
    pub(super) fn close_native_rhine(&mut self, cx: &mut Context<Self>) {
        if !self.rhine.active && !self.rhine.opening {
            return;
        }
        self.rhine
            .live
            .store(false, std::sync::atomic::Ordering::Release);
        let epoch = self.rhine.epoch.wrapping_add(1);
        let return_focus = self.rhine.return_focus.take();
        let writes = self.rhine.writes.clone();
        self.rhine = State {
            epoch,
            restore_focus: true,
            return_focus,
            writes,
            ..Default::default()
        };
        cx.notify();
    }
    fn refresh_native_rhine(&mut self, cx: &mut Context<Self>) {
        if self.rhine.catalog_busy || !self.rhine.active {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let epoch = self.rhine.epoch;
        self.rhine.catalog_busy = true;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            rt.rhine_catalog().await.map_err(|e| e.to_string())
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.epoch != epoch {
                    return;
                }
                app.rhine.catalog_busy = false;
                let Some(view) = app.rhine.view.clone() else {
                    return;
                };
                match result {
                    Ok(Page {
                        albums,
                        genres,
                        revision,
                        scan,
                        roots,
                        ..
                    }) => {
                        app.rhine.covers = albums
                            .iter()
                            .filter_map(|a| {
                                a.cover_url.as_ref().map(|u| (a.id.clone(), u.clone(), 0))
                            })
                            .collect();
                        app.rhine.loaded.clear();
                        view.update(cx, |p, cx| {
                            p.set_genres(genres, cx);
                            p.replace_catalog(albums, revision, cx);
                            p.set_library_status(roots,scan.clone(),cx);
                            if scan.running { p.status="正在扫描音乐库…".into(); }
                        });
                        let selected = (!view.read(cx).demonstration_active()).then(||view.read(cx).selected_album().map(|a| a.id.clone())).flatten();
                        if let Some(id) = selected {
                            app.load_rhine_selected(id, cx)
                        }
                    }
                    Err(e) => view.update(cx, |p, cx| p.set_catalog_error(e, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn tick_native_rhine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.rhine.active {
            return;
        }
        let (Some(rt), Some(view)) = (self.runtime.clone(), self.rhine.view.clone()) else {
            return;
        };
        // Keep the last frame while a song is still opening instead of waiting for it.
        let Some(state) = rt.app().playback().try_shared_snapshot() else {
            return;
        };
        let entry = state.window.as_ref().and_then(|w| w.current.as_ref());
        if let Some(audio) = &self.rhine.audio {
            let transport =
                match state.clock.state {
                    PlaybackTransportState::Loading => "loading",
                    PlaybackTransportState::Playing => "playing",
                    PlaybackTransportState::Paused | PlaybackTransportState::Stalled => "paused",
                    PlaybackTransportState::Idle | PlaybackTransportState::Ended => {
                        if entry.is_some() { "paused" } else { "idle" }
                    }
                };
            #[cfg(windows)]
            let visible = crate::capture::extract_window_hwnd(window).is_some_and(|hwnd| unsafe {
                windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
                    && !windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd).as_bool()
            });
            #[cfg(not(windows))]
            let visible = window.is_visible();
            audio.update(
                &view.read(cx).preferences,
                transport,
                visible && !self.rhine.host_panel,
            );
        }
        let playback_cover = entry.map(|e| {
            (
                e.entry_id.clone(),
                e.track
                    .as_ref()
                    .and_then(|t| t.cover_ref.clone().or_else(|| t.cover_source.clone()))
                    .or_else(|| {
                        e.snapshot_json
                            .as_deref()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .and_then(|v| v["cover"].as_str().map(str::to_owned))
                    }),
            )
        });
        if self.rhine.playback_cover != playback_cover {
            self.rhine.playback_cover = playback_cover.clone();
            if let Some((occurrence, Some(reference))) = playback_cover {
                let epoch = self.rhine.epoch;
                let copy = rt.clone();
                let task = gpui_tokio::Tokio::spawn(cx, async move {
                    for _ in 0..100 {
                        let r = copy.clone();
                        let u = reference.clone();
                        if let Ok(Some(bitmap)) =
                            tokio::task::spawn_blocking(move || cover(&r, &u, true)).await
                        {
                            return Some(bitmap);
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    None
                });
                cx.spawn(async move |weak, cx| {
                    let result = task.await.ok().flatten();
                    let _ = weak.update(cx, |app, cx| {
                        if app.rhine.epoch != epoch {
                            return;
                        }
                        if let (Some(bitmap), Some(view)) = (result, &app.rhine.view) {
                            view.update(cx, |v, cx| v.set_playback_cover(&occurrence, bitmap, cx));
                        }
                    });
                })
                .detach();
            }
        }
        let current = entry.map(|e| {
            let raw = e
                .snapshot_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .unwrap_or(Value::Null);
            let source = e
                .track
                .as_ref()
                .map(|t| t.source.as_str())
                .or_else(|| raw["source"].as_str())
                .unwrap_or("local");
            let mut projected = view.read(cx)
                .albums
                .iter()
                .flat_map(|a| &a.tracks)
                .find(|t| e.track.is_some() && t.id == e.track_id && t.source == source)
                .cloned()
                .unwrap_or_else(|| {
                    let t = e.track.as_ref();
                    twilight_pages::rhine::Track {
                        id: e.track_id.clone(),
                        album_id: raw["albumId"].as_str().unwrap_or_default().into(),
                        title: t
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| raw["title"].as_str().unwrap_or_default().into()),
                        artist: t
                            .map(|t| t.artist.clone())
                            .unwrap_or_else(|| raw["artist"].as_str().unwrap_or_default().into()),
                        album: t
                            .map(|t| t.album.clone())
                            .unwrap_or_else(|| raw["album"].as_str().unwrap_or_default().into()),
                        duration: state.clock.duration,
                        source: t
                            .map(|t| t.source.clone())
                            .unwrap_or_else(|| raw["source"].as_str().unwrap_or_default().into()),
                        format: t
                            .map(|t| t.codec.clone())
                            .unwrap_or_else(|| raw["format"].as_str().unwrap_or_default().into()),
                        sample_rate: t
                            .and_then(|t| t.sample_rate)
                            .or_else(|| raw["sampleRate"].as_i64()),
                        bits_per_sample: t
                            .and_then(|t| t.bits_per_sample)
                            .or_else(|| raw["bitDepth"].as_i64())
                            .or_else(|| raw["bitsPerSample"].as_i64()),
                        track_number: t
                            .and_then(|t| t.track_number)
                            .or_else(|| raw["trackNumber"].as_i64()),
                        disc_number: t
                            .and_then(|t| t.disc_number)
                            .or_else(|| raw["discNumber"].as_i64()),
                        bitrate: t
                            .and_then(|t| t.bitrate)
                            .or_else(|| raw["bitrate"].as_i64()),
                        ..Default::default()
                    }
                });
            projected.favorite = rt.observe_favorite(Some(e)).liked;
            projected
        });
        let transition = if rt
            .app()
            .settings()
            .snapshot()
            .audio_processing
            .crossfade_seconds
            > 0.
        {
            "fade-in-out"
        } else {
            "gapless"
        };
        view.update(cx, |p, cx| {
            p.set_playback(
                RhinePlayback {
                    occurrence: entry.map(|e| e.entry_id.clone()),
                    current,
                    clock: Some(state.clock.clone()),
                    volume: state.volume as f32,
                    transition: transition.into(),
                },
                cx,
            )
        });
        if !self.rhine.cover_busy && !self.rhine.covers.is_empty() {
            self.rhine.cover_busy = true;
            let epoch = self.rhine.epoch;
            let batch = (0..4)
                .filter_map(|_| self.rhine.covers.pop_front())
                .collect::<Vec<_>>();
            let copy = rt.clone();
            let task = gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    batch
                        .into_iter()
                        .map(|(id, url, retry)| {
                            let bitmap = cover(&copy, &url, false);
                            (id, url, retry, bitmap)
                        })
                        .collect::<Vec<_>>()
                })
                .await
            });
            cx.spawn(async move |weak, cx| {
                let result = task.await.ok().and_then(Result::ok);
                let _ = weak.update(cx, |app, cx| {
                    if app.rhine.epoch != epoch {
                        return;
                    }
                    app.rhine.cover_busy = false;
                    if let (Some(rows), Some(view)) = (result, app.rhine.view.clone()) {
                        for (id, url, retry, bitmap) in rows {
                            if let Some(bitmap) = bitmap {
                                app.rhine.loaded.insert(id.clone());
                                view.update(cx, |p, cx| p.set_cover(id, bitmap, cx))
                            } else if retry < 20
                                && (url.starts_with("http") || url.starts_with("twilight-media:"))
                            {
                                app.rhine.covers.push_back((id, url, retry + 1));
                            }
                        }
                    }
                });
            })
            .detach();
        }
        if self
            .rhine
            .catalog_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.rhine.catalog_at = Some(Instant::now());
        let epoch = self.rhine.epoch;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let Some(package) = session_package(&rt).await else { return Ok(None) };
            let db = rt.app().db().clone();
            tokio::task::spawn_blocking(move || {
                use twilight_core::twilight_db::library::get_browse_revision;
                Ok::<_, String>(Some((package, (
                    get_browse_revision(&db, "library").map_err(|e| e.to_string())?,
                    get_browse_revision(&db, "metadata").map_err(|e| e.to_string())?,
                ))))
            })
            .await
            .map_err(|e| e.to_string())?
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.epoch != epoch {
                    return;
                }
                match result {
                    Ok(None) => app.close_native_rhine(cx),
                    Ok(Some((package, _))) if app.rhine.package.as_ref() != Some(&package) => {
                        app.close_native_rhine(cx);
                        app.open_native_rhine(cx);
                    }
                    Ok(Some((_, stamp))) => {
                        let changed = app.rhine.stamp.is_some_and(|old| old != stamp);
                        app.rhine.stamp = Some(stamp);
                        if changed {
                            app.refresh_native_rhine(cx)
                        }
                    }
                    Err(e) => {
                        app.close_native_rhine(cx);
                        app.report_error(e, cx)
                    }
                }
            });
        })
        .detach();
    }
    fn load_rhine_selected(&mut self, id: String, cx: &mut Context<Self>) {
        let (Some(rt), Some(view)) = (self.runtime.clone(), self.rhine.view.clone()) else {
            return;
        };
        let Some(url) = view
            .read(cx)
            .albums
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.cover_url.clone())
        else {
            return;
        };
        if !self.rhine.selected_pending.insert(id.clone()) {
            return;
        }
        let epoch = self.rhine.epoch;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            for _ in 0..100 {
                let copy = rt.clone();
                let u = url.clone();
                if let Ok(Some(bitmap)) =
                    tokio::task::spawn_blocking(move || cover(&copy, &u, true)).await
                {
                    return Some(bitmap);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            None
        });
        cx.spawn(async move |weak, cx| {
            let bitmap = task.await.ok().flatten();
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.epoch != epoch {
                    return;
                }
                app.rhine.selected_pending.remove(&id);
                if let (Some(bitmap), Some(view)) = (bitmap, app.rhine.view.clone()) {
                    view.update(cx, |p, cx| p.set_selected_cover(id, bitmap, cx));
                }
            });
        })
        .detach();
    }

    fn persist_rhine_preferences(&mut self, value: Value, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let writes = self.rhine.writes.clone();
        let services = self.rhine.services.clone();
        let queue = self.rhine.queue.clone();
        {
            let mut pending = writes.pending.lock().unwrap();
            *pending = Some(value);
            if *writes.busy.borrow() {
                return;
            }
            writes.busy.send_replace(true);
        }
        let q = self.event_queue.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let mut error = None;
            loop {
                let value = {
                    let mut pending = writes.pending.lock().unwrap();
                    match pending.take() {
                        Some(v) => v,
                        None => {
                            writes.busy.send_replace(false);
                            break;
                        }
                    }
                };
                if let Err(e) = request(
                    &rt,
                    services.clone(),
                    queue.clone(),
                    "preferences.write",
                    json!({"value":value}),
                    &q,
                )
                .await
                {
                    error = Some(e)
                }
            }
            error.map_or(Ok(()), Err)
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |app, cx| {
                if let Err(e) = result {
                    app.report_error(format!("莱茵偏好保存失败：{e}"), cx)
                }
            });
        })
        .detach();
    }
    pub(super) fn native_rhine_action(&mut self, action: RhineAction, cx: &mut Context<Self>) {
        if !self.rhine.active {
            return;
        }
        match action {
            RhineAction::ChooseIntroductionResult=>{self.rhine_choose_introduction(cx);return;}
            RhineAction::ExportIntroductionTask(content)=>{self.rhine_export_introduction(content,cx);return;}
            RhineAction::AudioUnlock => {
                if let Some(audio) = &self.rhine.audio {
                    audio.unlock()
                }
                return;
            }
            RhineAction::UiSound { cue, pan, gain } => {
                if let Some(audio) = &self.rhine.audio {
                    audio.ui_sound(cue, pan, gain)
                }
                return;
            }
            RhineAction::ExitExperience => {
                self.request_rhine_exit(cx);
                return;
            }
            RhineAction::RefreshCatalog => {
                self.refresh_native_rhine(cx);
                return;
            }
            RhineAction::RequestSelectedCover { album_id } => {
                self.load_rhine_selected(album_id, cx);
                return;
            }
            RhineAction::SavePreferences(pref) => {
                self.rhine.prefs = pref.merge_experience(&self.rhine.prefs);
                self.persist_rhine_preferences(self.rhine.prefs.clone(), cx);
                return;
            }
            _ => {}
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let epoch = self.rhine.epoch;
        let q = self.event_queue.clone();
        let services = self.rhine.services.clone();
        let queue = self.rhine.queue.clone();
        if let RhineAction::ReadLyrics {
            occurrence,
            generation,
            force: _,
        } = action
        {
            let error_occurrence = occurrence.clone();
            let task = gpui_tokio::Tokio::spawn(cx, async move {
                rt.authorize_rhine(Permission::PlayerObserve)
                    .await
                    .map_err(|e| e.to_string())?;
                let e = rt
                    .app()
                    .playback()
                    .snapshot()
                    .window
                    .and_then(|w| w.current)
                    .filter(|e| e.entry_id == occurrence)
                    .ok_or("歌词对应曲目已变化")?;
                let result = rt.resolve_playing_occurrence(e).await?;
                Ok::<_, String>(RhineLyrics {
                    occurrence,
                    generation,
                    status: if result.lines.is_empty() {
                        LyricsStatus::Empty
                    } else {
                        LyricsStatus::Ready
                    },
                    lines: result
                        .lines
                        .iter()
                        .enumerate()
                        .map(crate::playing_lyrics::project_playing_line)
                        .collect::<Vec<_>>()
                        .into(),
                    format: if result.is_ttml {
                        "ttml"
                    } else if result.timed {
                        "lrc"
                    } else {
                        "text"
                    }
                    .into(),
                })
            });
            cx.spawn(async move |weak, cx| {
                let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
                let _ = weak.update(cx, |app, cx| {
                    if app.rhine.epoch != epoch {
                        return;
                    }
                    if let Some(view) = &app.rhine.view {
                        let lines = result.unwrap_or_else(|e| RhineLyrics {
                            occurrence: error_occurrence,
                            generation,
                            status: LyricsStatus::Error(e),
                            lines: Arc::from([]),
                            format: String::new(),
                        });
                        view.update(cx, |p, cx| p.set_lyrics(lines, cx))
                    }
                });
            })
            .detach();
            return;
        }
        let (method, args, request_id) = match &action {
            RhineAction::Host {
                method,
                params,
                request,
            } => (method.clone(), params.clone(), *request),
            RhineAction::TogglePlayback => ("player.toggle".into(), Value::Null, 0),
            RhineAction::Pause => ("player.pause".into(), Value::Null, 0),
            RhineAction::Stop => ("player.stop".into(), Value::Null, 0),
            RhineAction::Next => ("player.next".into(), Value::Null, 0),
            RhineAction::Previous => ("player.previous".into(), Value::Null, 0),
            RhineAction::Seek {
                occurrence,
                seconds,
            } => (
                "player.seek".into(),
                json!({"value":seconds,"occurrence":occurrence}),
                0,
            ),
            RhineAction::SetVolume(v) => ("player.volume".into(), json!({"value":v}), 0),
            RhineAction::SetRate(v) => ("player.rate".into(), json!({"value":v}), 0),
            RhineAction::SetTransition(v) => ("player.transition".into(), json!({"mode":v}), 0),
            RhineAction::ToggleFavorite { track_id } => {
                ("library.favorite".into(), json!({"id":track_id}), 0)
            }
            RhineAction::PlayAlbum { .. } => ("music.playAlbum".into(), Value::Null, 0),
            _ => return,
        };
        let m = method.clone();
        let live = self.rhine.live.clone();
        let play_command = matches!(
            method.as_str(),
            "music.playAlbum"
                | "player.play"
                | "player.playQueue"
                | "player.toggle"
                | "player.next"
                | "player.previous"
                | "radio.play"
                | "podcasts.play"
                | "network.play"
        );
        let before_play = if play_command {
            self.rhine.audio.as_ref().map(|a| a.before_play())
        } else {
            None
        };
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(fade) = before_play {
                fade.await;
            }
            if !live.load(std::sync::atomic::Ordering::Acquire) {
                return Err("体验会话已关闭".into());
            }
            if let RhineAction::PlayAlbum { album_id, track_id } = action {
                rt.rhine_play_album(&album_id, &track_id)
                    .await
                    .map(|_| Value::Null)
                    .map_err(|e| e.to_string())
            } else {
                request(&rt, services, queue, &m, args, &q).await
            }
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.epoch != epoch {
                    return;
                }
                if result.is_ok() && method == "host.exit" {
                    app.request_rhine_exit(cx);
                    return;
                }
                if play_command
                    && result.is_err()
                    && let Some(audio) = &app.rhine.audio
                {
                    audio.play_failed();
                }
                if request_id != 0 {
                    if let Some(view) = &app.rhine.view {
                        view.update(cx, |p, cx| {
                            p.finish_host_request(&method, request_id, result, cx)
                        });
                    }
                } else if let Err(e) = result {
                    app.report_error(e, cx)
                }
            });
        })
        .detach();
    }
}

pub(super) async fn request(
    rt: &Arc<TwilightRuntime>,
    services: Arc<rhine_host_services::ServicesState>,
    queue: Arc<rhine_library_bridge::QueueState>,
    method: &str,
    args: Value,
    q: &SharedEventQueue,
) -> Result<Value, String> {
    let desc = rt
        .authorize_rhine(Permission::UiInject)
        .await
        .map_err(|e| e.to_string())?;
    let permissions = desc
        .manifest
        .permissions
        .iter()
        .map(|p| p.as_str().to_owned())
        .collect::<Vec<_>>();
    if method == "host.panel" && args["name"] == "plugins"
        && !permissions.iter().any(|p| p == "plugins:manage")
    {
        return Err("该体验没有管理扩展的权限".into());
    }
    twilight_win32::webview_host::authorize_bridge_request(
        method,
        args.to_string().len(),
        &permissions,
        0,
    )
    .map_err(|e| e.message)?;
    if let Some(result) = rhine_host_services::dispatch(
        rt.clone(),
        services.clone(),
        method,
        args.clone(),
        q.clone(),
    )
    .await
    {
        return result;
    }
    if rhine_library_bridge::METHODS.contains(&method) {
        let copy = rt.clone();
        let method = method.to_owned();
        let (result, tracks) = tokio::task::spawn_blocking(move || {
            let mut tracks = Vec::new();
            let result =
                rhine_library_bridge::dispatch(&copy, &queue, &method, &args, &mut tracks).unwrap();
            (result, tracks)
        })
        .await
        .map_err(|e| e.to_string())?;
        if result.is_ok() {
            rhine_host_services::remember_saved_tracks(rt, &services, &tracks).await?;
        }
        return result;
    }
    match method {
        "host.capabilities" => {
            let mut result = host::dispatch_bridge_rpc(
                rt,
                PLUGIN_ID,
                Some(&desc.paths.data_dir),
                2,
                &permissions,
                method,
                args,
                q,
            )
            .await?;
            let methods = result["methods"].as_array_mut().ok_or("宿主能力列表无效")?;
            for &method in rhine_host_services::METHODS
                .iter()
                .chain(rhine_library_bridge::METHODS)
                .chain(
                    [
                        "music.library",
                        "music.metadata.read",
                        "music.metadata.write",
                        "music.metadata.operate",
                        "music.scan",
                        "player.transition",
                    ]
                    .iter(),
                )
            {
                if twilight_win32::webview_host::authorize_bridge_request(
                    method,
                    0,
                    &permissions,
                    0,
                )
                .is_ok()
                    && !methods.iter().any(|v| v == method)
                {
                    methods.push(method.into())
                }
            }
            Ok(result)
        }
        "music.library" => {
            let revision =
                twilight_core::twilight_db::library::get_browse_revision(rt.app().db(), "library")
                    .map_err(|e| e.to_string())?;
            if args["revision"].as_i64() == Some(revision) {
                return Ok(json!({"unchanged":true,"revision":revision}));
            }
            // This parameter is the caller's cache revision. A stale cache requests a
            // fresh first page; it is not a database read fence.
            let offset = bounded_page(&args, "offset", 0., 0., 10_000_000.)?;
            let limit = bounded_page(&args, "limit", 100., 1., 100.)?;
            serde_json::to_value(
                rt.rhine_library_page(offset, limit, None)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())
        }
        "music.metadata.read" => rt
            .rhine_document(None, None, false)
            .await
            .map_err(|e| e.to_string()),
        "music.metadata.write" => rt
            .rhine_document(Some(args), None, false)
            .await
            .map_err(|e| e.to_string()),
        "music.metadata.operate" => {
            let operation = args["operation"]
                .as_str()
                .ok_or("Missing metadata operation")?
                .to_owned();
            let value = args.get("body").cloned().unwrap_or_else(|| json!({}));
            rt.rhine_music_operation(&operation, value)
                .await
                .map_err(|e| e.to_string())
        }
        "music.scan" => {
            if let Some(values) = args["roots"].as_array() {
                if values.len() > 100 {
                    return Err("Invalid library folders".into());
                }
                let mut roots = Vec::new();
                for value in values {
                    let root = value
                        .as_str()
                        .filter(|s| s.encode_utf16().count() <= 4096)
                        .ok_or("Invalid library folders")?
                        .to_owned();
                    if !roots.contains(&root) {
                        roots.push(root)
                    }
                }
                rt.app()
                    .update_settings(|settings| settings.library_folders = roots)
                    .map_err(|e| e.to_string())?;
            }
            host::dispatch_bridge_rpc(
                rt,
                PLUGIN_ID,
                Some(&desc.paths.data_dir),
                2,
                &permissions,
                "library.scan",
                args,
                q,
            )
            .await
        }
        "player.transition" => {
            let mode = args["mode"]
                .as_str()
                .filter(|s| matches!(*s, "gapless" | "fade-in-out"))
                .ok_or("当前宿主支持无缝播放和交叉淡化")?
                .to_owned();
            let app = rt.app().clone();
            tokio::task::spawn_blocking(move || {
                let native = app
                    .playback()
                    .native()
                    .ok_or("音频引擎不可用，设置未更改")?;
                let base = native.dsp.rack_state();
                let mut next = base.clone();
                next.processing.gapless = true;
                next.processing.crossfade_seconds = if mode == "gapless" {
                    0.
                } else {
                    base.processing.crossfade_seconds.max(2.)
                };
                app.save_dsp_rack(&base, next).map_err(|e| e.to_string())?;
                Ok::<_, String>(Value::Null)
            })
            .await
            .map_err(|e| e.to_string())?
        }
        "player.seek" => {
            if let Some(id) = args["occurrence"].as_str() {
                let duration = rt.app().playback().snapshot().clock.duration.max(0.0);
                let position = args["value"]
                    .as_f64()
                    .filter(|v| v.is_finite() && (0.0..=duration).contains(v))
                    .ok_or("Value outside supported range")?;
                rt.app()
                    .playback()
                    .seek_occurrence(id, position)
                    .map_err(|e| e.to_string())?;
                return Ok(Value::Null);
            }
            host::dispatch_bridge_rpc(
                rt,
                PLUGIN_ID,
                Some(&desc.paths.data_dir),
                2,
                &permissions,
                method,
                args,
                q,
            )
            .await
        }
        _ => {
            host::dispatch_bridge_rpc(
                rt,
                PLUGIN_ID,
                Some(&desc.paths.data_dir),
                2,
                &permissions,
                method,
                args,
                q,
            )
            .await
        }
    }
}

pub(super) fn bounded_page(
    args: &Value,
    key: &str,
    default: f64,
    min: f64,
    max: f64,
) -> Result<usize, String> {
    let raw = &args[key];
    let value = if raw.is_null() {
        default
    } else {
        raw.as_f64().ok_or("Value outside supported range")?
    };
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err("Value outside supported range".into());
    }
    Ok(value.floor() as usize)
}

#[cfg(test)]
mod tests {
    use super::bounded_page;
    use serde_json::json;

    #[test]
    fn library_paging_rejects_outside_values_and_keeps_source_defaults() {
        for value in [json!(-1), json!(0), json!(501), json!("2")] {
            assert!(bounded_page(&json!({"limit": value}), "limit", 200., 1., 500.).is_err());
        }
        assert_eq!(bounded_page(&json!({}), "limit", 200., 1., 500.).unwrap(), 200);
        assert_eq!(bounded_page(&json!({"limit": null}), "limit", 200., 1., 500.).unwrap(), 200);
        assert_eq!(bounded_page(&json!({"limit": 20.8}), "limit", 200., 1., 500.).unwrap(), 20);
    }
}
