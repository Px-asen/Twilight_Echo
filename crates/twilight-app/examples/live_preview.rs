//! Interactive Desktop Live Preview Launcher (`live_preview`).
//!
//! Boots a frameless `1495x883` Blurred/Acrylic GPUI window mounting the real
//! M2 `AppShellView` (`40px` `TitleBar`, `SideMenu`, DX11 `LiquidGlass` `PlayerBar`,
//! `VolumeDrawer`, `QueueDrawer`, `PlayerHifiPanel`, toggleable DX11 `FluidBackdropView`),
//! synchronized read-only from legacy `%APPDATA%\TwilightEcho` via `AppCore` and wired to
//! live `twilight-audio-engine.dll` audio playback.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, MouseButton, Render, SharedString, TitlebarOptions,
    Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, div, px, rgb, rgba, size,
    uniform_list,
};
use tracing::{info, warn};
use twilight_core::tae::Engine;
use twilight_core::tae::analysis::VisualizationLease;
use twilight_core::tae::types::VisualizationOptions;
use twilight_core::twilight_db::library::{
    LibraryPagedReader, LibraryQuery, TrackRecord, query_window_snapshot,
};
use twilight_core::twilight_db::queue::{
    LibraryQueueEdit, QueueInsertItem, edit_library_queue, read_queue_page,
};
use twilight_core::{
    AppCore, AppCorePaths, CoreRuntimeInfo, PlaybackOrderMode, PlaybackTransportState, ScanMode,
};
use twilight_gpu_fx::{
    FluidBackdropState, FluidBackdropSurface, FluidCoverTransition, FluidPhaseIntegrator,
    FluidPhaseStepInput, MaterialTone, create_fallback_fluid_cover, extract_low_frequency_energy,
};
use twilight_shell::player_bar::PlayerBarMode;
use twilight_shell::title_bar::TitleBarTool;
use twilight_shell::view_model::{
    HifiStatusChip, HifiStatusTone, PlayModeKind, QueueRowViewModel, ShellAction, ShellActions,
    ShellPlaybackState, ShellViewModel,
};
use twilight_shell::{AppShellView, ResolvedShellGeometry};
use twilight_theme::{BUILT_IN_THEME_PRESET_IDS, BuiltInThemePresetId, ThemeMode};
use twilight_ui::{
    ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant, FluidBackdropView,
};

const WINDOW_DEFAULT_WIDTH: f32 = 1495.0;
const WINDOW_DEFAULT_HEIGHT: f32 = 883.0;
const MAX_HYDRATED_TRACKS: usize = 2000;
const HYDRATE_PAGE_SIZE: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackFilter {
    All,
    HiRes,
    Lossless,
    Favorites,
}

impl TrackFilter {
    const fn label(self) -> &'static str {
        match self {
            Self::All => "All Tracks",
            Self::HiRes => "Hi-Res",
            Self::Lossless => "Lossless",
            Self::Favorites => "Favorites",
        }
    }
}

#[derive(Debug, Clone)]
enum PreviewEvent {
    Shell(ShellAction),
    PlayTrackIndex(usize),
    SelectPreset(BuiltInThemePresetId),
    ToggleTone,
    ToggleFluid,
    CyclePlayerBarMode,
    SelectFilter(TrackFilter),
}

type SharedEventQueue = Arc<Mutex<Vec<PreviewEvent>>>;

fn push_preview_event(queue: &SharedEventQueue, event: PreviewEvent) {
    if let Ok(mut guard) = queue.lock() {
        guard.push(event);
    }
}

#[derive(Debug, Clone)]
struct TrackDisplayRow {
    pos: usize,
    id: String,
    title: String,
    artist: String,
    album: String,
    badge: String,
    duration: f64,
    is_hi_res: bool,
}

struct PreviewController {
    core: Arc<AppCore>,
    _vis_lease: Option<VisualizationLease>,
    all_tracks: Vec<TrackRecord>,
    filtered_indices: Vec<usize>,
    display_rows: Arc<Vec<TrackDisplayRow>>,
    active_filter: TrackFilter,
    legacy_sync_summary: String,
    fluid_enabled: bool,
    fluid_surface: Arc<FluidBackdropSurface>,
    fluid_integrator: FluidPhaseIntegrator,
    fluid_transition: FluidCoverTransition,
    last_fluid_key: String,
    last_tick: Instant,
    muted_restore_volume: Option<f64>,
    event_queue: SharedEventQueue,
}

impl Drop for PreviewController {
    fn drop(&mut self) {
        let _ = self.core.shutdown();
    }
}

impl PreviewController {
    fn new(event_queue: SharedEventQueue) -> Self {
        let base_dir = preview_runtime_dir();
        let data_dir = base_dir.join("preview-data").join("data");
        let cache_dir = base_dir.join("preview-data").join("cache");
        let paths = AppCorePaths::from_dirs(&data_dir, &cache_dir);
        let detected_legacy = paths.legacy_userdata_dir.clone();

        let engine = match Engine::new() {
            Ok(eng) => {
                info!("Loaded live twilight-audio-engine.dll");
                Some(Arc::new(eng))
            }
            Err(err) => {
                warn!("Audio engine unavailable ({err}); running UI preview in silent mode");
                None
            }
        };

        let core = AppCore::bootstrap(paths, engine, true)
            .expect("failed to bootstrap AppCore preview workspace");

        let vis_lease = core.playback().acquire_visualization_lease().ok();
        let (mut total_db_tracks, mut all_tracks) = load_library_tracks(&core);
        if all_tracks.is_empty() {
            let demo_dir = cache_dir.join("demo");
            let demo_wav = demo_dir.join("Twilight Echo Preview Chime.wav");
            if write_preview_demo_wav(&demo_wav, 8.0).is_ok() {
                let _ = core.scan_directory(vec![demo_dir], ScanMode::Full);
                (total_db_tracks, all_tracks) = load_library_tracks(&core);
            }
        }

        let legacy_sync_summary = match core.last_legacy_sync_report() {
            Some(rep) => {
                let src_note = detected_legacy
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "%APPDATA%\\TwilightEcho".to_owned());
                format!(
                    "Read-only sync ({src_note}): {total_db_tracks} library track(s) (loaded {}, +{} new, {} playlist(s))",
                    all_tracks.len(),
                    rep.tracks_synced,
                    rep.playlists_synced,
                )
            }
            None => format!(
                "Preview workspace active ({} of {total_db_tracks} track(s) loaded)",
                all_tracks.len(),
            ),
        };

        let fallback_cover = Arc::new(create_fallback_fluid_cover("#5b6cf9", MaterialTone::Dark));
        let fluid_surface = Arc::new(FluidBackdropSurface::new(FluidBackdropState {
            prev_cover: fallback_cover.clone(),
            curr_cover: fallback_cover.clone(),
            phase: 0.0,
            swell: 0.0,
            transition: 1.0,
            tone: MaterialTone::Dark,
            opacity: 0.82,
        }));

        let mut controller = Self {
            core,
            _vis_lease: vis_lease,
            all_tracks,
            filtered_indices: Vec::new(),
            display_rows: Arc::new(Vec::new()),
            active_filter: TrackFilter::All,
            legacy_sync_summary,
            fluid_enabled: true,
            fluid_surface,
            fluid_integrator: FluidPhaseIntegrator::new(0.0, false),
            fluid_transition: FluidCoverTransition::new(fallback_cover),
            last_fluid_key: String::new(),
            last_tick: Instant::now(),
            muted_restore_volume: None,
            event_queue,
        };
        controller.set_filter(TrackFilter::All);
        controller
    }

    fn set_filter(&mut self, filter: TrackFilter) {
        self.active_filter = filter;
        self.filtered_indices = self
            .all_tracks
            .iter()
            .enumerate()
            .filter(|(_, tr)| match filter {
                TrackFilter::All => true,
                TrackFilter::HiRes => tr.is_hi_res,
                TrackFilter::Lossless => tr.is_lossless,
                TrackFilter::Favorites => tr.is_favorite,
            })
            .map(|(idx, _)| idx)
            .collect();
        let rows: Vec<TrackDisplayRow> = self
            .filtered_indices
            .iter()
            .filter_map(|&idx| self.all_tracks.get(idx))
            .enumerate()
            .map(|(pos, tr)| TrackDisplayRow {
                pos,
                id: tr.id.clone(),
                title: tr.title.clone(),
                artist: tr.artist.clone(),
                album: tr.album.clone(),
                badge: format_track_spec_badge(tr),
                duration: tr.duration,
                is_hi_res: tr.is_hi_res,
            })
            .collect();
        self.display_rows = Arc::new(rows);
    }

    fn play_filtered_position(&mut self, filtered_pos: usize, mode: PlaybackOrderMode) {
        if filtered_pos >= self.filtered_indices.len() {
            return;
        }
        let items: Vec<QueueInsertItem> = self
            .filtered_indices
            .iter()
            .filter_map(|&idx| self.all_tracks.get(idx))
            .map(|tr| QueueInsertItem {
                track_id: tr.id.clone(),
                snapshot_json: None,
            })
            .collect();
        if let Err(err) =
            self.core
                .playback()
                .load_tracks(&items, filtered_pos, mode, "library", true)
        {
            warn!("Failed to start track playback: {err}");
        }
    }

    fn resolve_cover_url(&self, track: &TrackRecord) -> Option<String> {
        let cover_ref = track.cover_ref.as_deref()?;
        resolve_cover_path_in_dirs(
            cover_ref,
            &self.core.paths().cover_cache_dir,
            self.core.paths().legacy_userdata_dir.as_deref(),
        )
        .map(|p| path_to_file_url(&p))
    }

    fn sync_into_shell(&mut self, shell: &mut AppShellView) {
        let now_ms = now_epoch_ms();
        let pb_state = match self.core.playback().tick(now_ms) {
            Ok(st) => st,
            Err(_) => self.core.playback().snapshot(),
        };

        let dt_secs = self.last_tick.elapsed().as_secs_f64().clamp(0.0, 0.1);
        self.last_tick = Instant::now();

        let is_playing = matches!(
            pb_state.clock.state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        );
        let is_buffering = pb_state.clock.state == PlaybackTransportState::Loading;

        let mut spectrum_f32 = Vec::new();
        let mut waveform_f32 = Vec::new();
        if is_playing
            && let Ok(vis) = self
                .core
                .playback()
                .sample_visualization(&VisualizationOptions::default())
        {
            spectrum_f32 = vis.spectrum.iter().map(|&v| v as f32).collect();
            waveform_f32 = vis.waveform.iter().map(|&v| v as f32).collect();
        }

        let cur_entry = pb_state.window.as_ref().and_then(|w| w.current.as_ref());
        let cur_track = cur_entry.and_then(|e| e.track.as_ref());
        let cover_url = cur_track.and_then(|t| self.resolve_cover_url(t));

        let cur_sr = cur_track
            .and_then(|t| t.sample_rate)
            .and_then(|sr| u32::try_from(sr).ok())
            .unwrap_or(48_000);
        let low_energy = extract_low_frequency_energy(&spectrum_f32, cur_sr);
        let phase_state = self.fluid_integrator.step(FluidPhaseStepInput {
            dt_seconds: dt_secs,
            playing: is_playing,
            speed_multiplier: 1.0,
            tempo_multiplier: 1.0,
            low_freq_energy: low_energy,
            audio_reactive: is_playing && !spectrum_f32.is_empty(),
        });
        let transition_progress = self.fluid_transition.advance_ms((dt_secs * 1000.0) as f32);

        let tone = if shell.model.theme_mode == ThemeMode::Dark || shell.model.window.immersive {
            MaterialTone::Dark
        } else {
            MaterialTone::Light
        };

        let next_fluid_key = cur_track
            .map(|t| format!("{}::{}", t.album_key, tone_tag(tone)))
            .unwrap_or_else(|| format!("default::{}", tone_tag(tone)));
        if next_fluid_key != self.last_fluid_key {
            self.last_fluid_key = next_fluid_key.clone();
            let accent = cur_track
                .map(|t| deterministic_accent_hex(&t.album_key))
                .unwrap_or_else(|| "#5b6cf9".to_owned());
            let cover = Arc::new(create_fallback_fluid_cover(&accent, tone));
            self.fluid_transition.set_cover(cover, false);
        }

        self.fluid_surface.update_state(FluidBackdropState {
            prev_cover: self.fluid_transition.prev_cover().clone(),
            curr_cover: self.fluid_transition.curr_cover().clone(),
            phase: phase_state.phase as f32,
            swell: phase_state.swell as f32,
            transition: transition_progress,
            tone,
            opacity: if shell.model.theme_mode == ThemeMode::Light {
                0.55
            } else {
                0.84
            },
        });

        let queue_rows = if let Some(ref win) = pb_state.window {
            let page = read_queue_page(self.core.db(), &win.queue.id, 0, 120).ok();
            let rows = page
                .map(|p| {
                    p.items
                        .into_iter()
                        .map(|item| {
                            let (title, artist, cov) = match item.track {
                                Some(ref t) => {
                                    (t.title.clone(), t.artist.clone(), self.resolve_cover_url(t))
                                }
                                None => (item.track_id.clone(), String::new(), None),
                            };
                            QueueRowViewModel {
                                index: item.position,
                                track_id: item.track_id,
                                queue_entry_id: item.entry_id,
                                title,
                                artist,
                                cover_url: cov,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            shell.model.queue.queue_id = win.queue.id.clone();
            shell.model.queue.revision = win.queue.revision.max(0) as u64;
            shell.model.queue.total = win.queue.total;
            shell.model.queue.current_index = usize::try_from(win.queue.index).ok();
            shell.model.queue.selected_entry_id = win.queue.selected_entry_id.clone();
            rows
        } else {
            shell.model.queue.total = 0;
            shell.model.queue.current_index = None;
            shell.model.queue.selected_entry_id = None;
            Vec::new()
        };
        shell.model.queue.rows = queue_rows;

        let duration_sec = if pb_state.clock.duration > 0.0 {
            pb_state.clock.duration
        } else {
            cur_track.map_or(0.0, |t| t.duration)
        };

        shell.model.playback = ShellPlaybackState {
            track_id: cur_entry.map(|e| e.track_id.clone()),
            title: cur_track
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "Select a track to play".to_owned()),
            artist: cur_track
                .map(|t| t.artist.clone())
                .unwrap_or_else(|| "Twilight Echo GPUI Live Preview".to_owned()),
            album: cur_track.map(|t| t.album.clone()).unwrap_or_default(),
            cover_url,
            is_playing,
            is_buffering,
            is_live: false,
            is_favorite: cur_track.is_some_and(|t| t.is_favorite),
            favorite_supported: cur_track.is_some(),
            position_sec: pb_state.clock.position,
            duration_sec,
            volume: pb_state.volume as f32,
            muted: self.muted_restore_volume.is_some() && pb_state.volume <= 0.0001,
            play_mode: to_shell_play_mode(pb_state.play_mode),
            desktop_lyrics_on: false,
            attached_lyric_mode: false,
            attached_lyric_line: None,
            spectrum: spectrum_f32,
            waveform: waveform_f32,
        };

        if let Some(t) = cur_track {
            let sr = t.sample_rate.unwrap_or(44_100) as u32;
            let bd = t.bits_per_sample.unwrap_or(16) as u16;
            shell.model.hifi.sample_rate_hz = sr;
            shell.model.hifi.bit_depth = bd;
            shell.model.hifi.codec = infer_codec_label(t);
            shell.model.hifi.output_chain_summary = format!(
                "{:.1} kHz · {}-bit {} -> WASAPI",
                f64::from(sr) / 1000.0,
                bd,
                shell.model.hifi.codec
            );
            shell.model.hifi.chips = vec![
                HifiStatusChip {
                    label: if t.is_hi_res {
                        "Hi-Res"
                    } else if t.is_lossless {
                        "Lossless"
                    } else {
                        "Standard"
                    }
                    .to_owned(),
                    tone: if t.is_hi_res || t.is_lossless {
                        HifiStatusTone::Success
                    } else {
                        HifiStatusTone::Muted
                    },
                    tooltip: None,
                },
                HifiStatusChip {
                    label: if is_playing { "TAE Active" } else { "TAE Idle" }.to_owned(),
                    tone: if is_playing {
                        HifiStatusTone::Success
                    } else {
                        HifiStatusTone::Muted
                    },
                    tooltip: None,
                },
            ];
        }
    }
}

struct LivePreviewRoot {
    shell: Entity<AppShellView>,
    state: Arc<Mutex<PreviewController>>,
}

impl LivePreviewRoot {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ActiveThemeState::init_global(cx);
        ActiveThemeState::update_global(cx, |theme| {
            theme.set_mode(ThemeMode::Dark, true);
        });

        let event_queue: SharedEventQueue = Arc::new(Mutex::new(Vec::new()));
        let controller = Arc::new(Mutex::new(PreviewController::new(event_queue.clone())));
        let runtime_info = CoreRuntimeInfo::default();

        let queue_shell = event_queue.clone();
        let actions = ShellActions::with_handler(move |action| {
            push_preview_event(&queue_shell, PreviewEvent::Shell(action.clone()));
        });

        let mut model = ShellViewModel::default();
        model.window.width = WINDOW_DEFAULT_WIDTH;
        model.window.height = WINDOW_DEFAULT_HEIGHT;
        model.window.scroll_behind_caption = true;

        let mut shell_view = AppShellView::with_model(&runtime_info, model, actions);
        {
            let mut ctrl = controller.lock().expect("controller lock");
            ctrl.sync_into_shell(&mut shell_view);
        }

        let ctrl_render = controller.clone();
        shell_view.set_content_renderer(Arc::new(move |shell_model, geom| {
            render_preview_content(&ctrl_render, shell_model, geom)
        }));

        let shell = cx.new(|_| shell_view);
        spawn_event_and_tick_loop(window, cx, controller.clone(), event_queue);

        Self {
            shell,
            state: controller,
        }
    }

    fn handle_event(&mut self, event: PreviewEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PreviewEvent::Shell(action) => self.handle_shell_action(action, window, cx),
            PreviewEvent::PlayTrackIndex(filtered_pos) => {
                let mut ctrl = self.state.lock().expect("controller lock");
                let mode = ctrl.core.playback().snapshot().play_mode;
                ctrl.play_filtered_position(filtered_pos, mode);
                self.shell.update(cx, |view, _| ctrl.sync_into_shell(view));
            }
            PreviewEvent::SelectPreset(preset_id) => {
                ActiveThemeState::update_global(cx, |theme| {
                    theme.set_preset(preset_id);
                });
                self.shell.update(cx, |view, _| {
                    view.model.preset_id = preset_id;
                    let mut ctrl = self.state.lock().expect("controller lock");
                    ctrl.sync_into_shell(view);
                });
            }
            PreviewEvent::ToggleTone => {
                let next_mode = self.shell.read(cx).model.theme_mode;
                let flipped = match next_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light | ThemeMode::System => ThemeMode::Dark,
                };
                ActiveThemeState::update_global(cx, |theme| {
                    theme.set_mode(flipped, flipped == ThemeMode::Dark);
                });
                self.shell.update(cx, |view, _| {
                    view.model.theme_mode = flipped;
                    let mut ctrl = self.state.lock().expect("controller lock");
                    ctrl.sync_into_shell(view);
                });
            }
            PreviewEvent::ToggleFluid => {
                let mut ctrl = self.state.lock().expect("controller lock");
                ctrl.fluid_enabled = !ctrl.fluid_enabled;
                self.shell.update(cx, |view, _| ctrl.sync_into_shell(view));
            }
            PreviewEvent::CyclePlayerBarMode => {
                self.shell.update(cx, |view, _| {
                    view.model.player_bar_mode = match view.model.player_bar_mode {
                        PlayerBarMode::Standard => PlayerBarMode::Compact,
                        PlayerBarMode::Compact => PlayerBarMode::Mini,
                        PlayerBarMode::Mini => PlayerBarMode::Standard,
                    };
                });
            }
            PreviewEvent::SelectFilter(filter) => {
                let mut ctrl = self.state.lock().expect("controller lock");
                ctrl.set_filter(filter);
            }
        }
        cx.notify();
    }

    fn handle_shell_action(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ShellAction::WindowMinimize => {
                window.minimize_window();
                return;
            }
            ShellAction::WindowMaximizeOrRestore => {
                window.zoom_window();
                self.shell.update(cx, |view, _| {
                    view.model.window.maximized = window.is_maximized();
                });
                return;
            }
            ShellAction::WindowClose => {
                let ctrl = self.state.lock().expect("controller lock");
                let _ = ctrl.core.shutdown();
                window.remove_window();
                cx.quit();
                return;
            }
            ShellAction::ToggleMenu => {
                self.shell.update(cx, |view, _| {
                    view.model.menu_open = !view.model.menu_open;
                });
            }
            ShellAction::SelectPage(page_id) => {
                let mut ctrl = self.state.lock().expect("controller lock");
                match page_id.as_str() {
                    "allSongs" | "home" | "library" => ctrl.set_filter(TrackFilter::All),
                    "favorites" | "liked" => ctrl.set_filter(TrackFilter::Favorites),
                    "albums" | "lossless" => ctrl.set_filter(TrackFilter::Lossless),
                    "hiRes" | "hires" => ctrl.set_filter(TrackFilter::HiRes),
                    _ => {}
                }
                self.shell.update(cx, |view, _| {
                    view.model.active_page_id = page_id.clone();
                    view.model.active_route_title = match page_id.as_str() {
                        "allSongs" | "home" | "library" => "Library Songs".to_owned(),
                        "favorites" | "liked" => "Favorite Tracks".to_owned(),
                        "albums" | "lossless" => "Lossless & Albums".to_owned(),
                        "hiRes" | "hires" => "Hi-Res Masters".to_owned(),
                        _ => "Twilight Echo Live Preview".to_owned(),
                    };
                });
            }
            ShellAction::ToggleVolumeDrawer => {
                self.shell.update(cx, |view, _| {
                    view.model.volume_drawer_open = !view.model.volume_drawer_open;
                });
            }
            ShellAction::ToggleQueueDrawer => {
                self.shell.update(cx, |view, _| {
                    view.model.queue.open = !view.model.queue.open;
                });
            }
            ShellAction::ToggleHifiPanel => {
                self.shell.update(cx, |view, _| {
                    view.model.hifi.open = !view.model.hifi.open;
                });
            }
            ShellAction::ResizeHifiPanel(w) => {
                self.shell.update(cx, |view, _| {
                    view.model.hifi.width_px = w;
                });
            }
            ShellAction::OpenTool(tool) => match tool {
                TitleBarTool::Appearance => {
                    let next_mode = match self.shell.read(cx).model.theme_mode {
                        ThemeMode::Dark => ThemeMode::Light,
                        _ => ThemeMode::Dark,
                    };
                    ActiveThemeState::update_global(cx, |theme| {
                        theme.set_mode(next_mode, next_mode == ThemeMode::Dark);
                    });
                    self.shell.update(cx, |view, _| {
                        view.model.theme_mode = next_mode;
                    });
                }
                TitleBarTool::Dsp => {
                    self.shell.update(cx, |view, _| {
                        view.model.hifi.open = !view.model.hifi.open;
                    });
                }
                _ => {}
            },
            ShellAction::OpenPlayingPage | ShellAction::ExitPlayingPage => {
                let mut ctrl = self.state.lock().expect("controller lock");
                ctrl.fluid_enabled = !ctrl.fluid_enabled;
            }
            ShellAction::TogglePlayPause => {
                let mut ctrl = self.state.lock().expect("controller lock");
                let st = ctrl.core.playback().snapshot();
                if st.window.is_none() {
                    let mode = st.play_mode;
                    ctrl.play_filtered_position(0, mode);
                } else if matches!(
                    st.clock.state,
                    PlaybackTransportState::Playing | PlaybackTransportState::Loading
                ) {
                    let _ = ctrl.core.playback().pause();
                } else {
                    let _ = ctrl.core.playback().play();
                }
            }
            ShellAction::NextTrack => {
                let ctrl = self.state.lock().expect("controller lock");
                let _ = ctrl.core.playback().next(true);
            }
            ShellAction::PreviousTrack => {
                let ctrl = self.state.lock().expect("controller lock");
                let _ = ctrl.core.playback().previous(true);
            }
            ShellAction::SeekRatio(ratio) => {
                let ctrl = self.state.lock().expect("controller lock");
                let dur = self.shell.read(cx).model.playback.duration_sec;
                if dur > 0.0 {
                    let _ = ctrl
                        .core
                        .playback()
                        .seek(dur * f64::from(ratio.clamp(0.0, 1.0)));
                }
            }
            ShellAction::SetVolume(vol) => {
                let mut ctrl = self.state.lock().expect("controller lock");
                ctrl.muted_restore_volume = None;
                let _ = ctrl.core.playback().set_volume(f64::from(vol));
            }
            ShellAction::SetVolumeUnity => {
                let mut ctrl = self.state.lock().expect("controller lock");
                ctrl.muted_restore_volume = None;
                let _ = ctrl.core.playback().set_volume(1.0);
            }
            ShellAction::ToggleMute => {
                let mut ctrl = self.state.lock().expect("controller lock");
                if let Some(prev) = ctrl.muted_restore_volume.take() {
                    let _ = ctrl.core.playback().set_volume(prev);
                } else {
                    let cur = ctrl.core.playback().snapshot().volume;
                    ctrl.muted_restore_volume = Some(if cur > 0.01 { cur } else { 0.72 });
                    let _ = ctrl.core.playback().set_volume(0.0);
                }
            }
            ShellAction::CyclePlayMode => {
                let ctrl = self.state.lock().expect("controller lock");
                let next = match ctrl.core.playback().snapshot().play_mode {
                    PlaybackOrderMode::Sequential => PlaybackOrderMode::ListLoop,
                    PlaybackOrderMode::ListLoop => PlaybackOrderMode::Repeat,
                    PlaybackOrderMode::Repeat => PlaybackOrderMode::Shuffle,
                    PlaybackOrderMode::Shuffle | PlaybackOrderMode::Heart => {
                        PlaybackOrderMode::Sequential
                    }
                };
                let _ = ctrl.core.playback().set_play_mode(next);
            }
            ShellAction::QueuePlayEntry(entry_id) => {
                let ctrl = self.state.lock().expect("controller lock");
                let st = ctrl.core.playback().snapshot();
                if let Some(ref win) = st.window {
                    if edit_library_queue(
                        ctrl.core.db(),
                        &win.queue.id,
                        win.queue.revision,
                        LibraryQueueEdit::Select { entry_id },
                    )
                    .is_ok()
                    {
                        let _ =
                            ctrl.core
                                .playback()
                                .bind_queue(&win.queue.id, st.play_mode, true, 0.0);
                    }
                }
            }
            ShellAction::QueueRemoveEntry(entry_id) => {
                let ctrl = self.state.lock().expect("controller lock");
                let st = ctrl.core.playback().snapshot();
                if let Some(ref win) = st.window {
                    if edit_library_queue(
                        ctrl.core.db(),
                        &win.queue.id,
                        win.queue.revision,
                        LibraryQueueEdit::Remove {
                            entry_ids: vec![entry_id],
                        },
                    )
                    .is_ok()
                    {
                        let playing = matches!(
                            st.clock.state,
                            PlaybackTransportState::Playing | PlaybackTransportState::Loading
                        );
                        let _ = ctrl.core.playback().bind_queue(
                            &win.queue.id,
                            st.play_mode,
                            playing,
                            st.clock.position,
                        );
                    }
                }
            }
            ShellAction::QueueClear => {
                let ctrl = self.state.lock().expect("controller lock");
                let _ = ctrl.core.playback().stop();
                self.shell.update(cx, |view, _| {
                    view.model.queue.rows.clear();
                    view.model.queue.total = 0;
                    view.model.queue.open = false;
                });
            }
            _ => {}
        }

        let mut ctrl = self.state.lock().expect("controller lock");
        self.shell.update(cx, |view, _| ctrl.sync_into_shell(view));
    }
}

impl Render for LivePreviewRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.shell.clone()
    }
}

fn spawn_event_and_tick_loop(
    window: &mut Window,
    cx: &mut Context<LivePreviewRoot>,
    controller: Arc<Mutex<PreviewController>>,
    event_queue: SharedEventQueue,
) {
    let weak_root = cx.entity().downgrade();

    window
        .spawn(cx, async move |async_window| {
            loop {
                async_window
                    .background_executor()
                    .timer(Duration::from_millis(16))
                    .await;

                let batch: Vec<PreviewEvent> = event_queue
                    .lock()
                    .map(|mut q| std::mem::take(&mut *q))
                    .unwrap_or_default();

                let ctrl_clone = controller.clone();
                let had_events = !batch.is_empty();
                let res = async_window.update(|window, app| {
                    let _ = weak_root.update(app, |root, cx| {
                        for ev in batch {
                            root.handle_event(ev, window, cx);
                        }
                        let mut ctrl = ctrl_clone.lock().expect("controller lock");
                        let fluid_on = ctrl.fluid_enabled;
                        let st = ctrl.core.playback().snapshot();
                        let playing = matches!(
                            st.clock.state,
                            PlaybackTransportState::Playing | PlaybackTransportState::Loading
                        );
                        if had_events || playing || fluid_on {
                            root.shell.update(cx, |view, _| {
                                ctrl.sync_into_shell(view);
                            });
                            cx.notify();
                        }
                    });
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();
}

fn render_preview_content(
    ctrl_arc: &Arc<Mutex<PreviewController>>,
    shell_model: &ShellViewModel,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let dark = shell_model.theme_mode == ThemeMode::Dark || shell_model.window.immersive;
    let ink = if dark { rgb(0xf4f6fa) } else { rgb(0x111827) };
    let muted = if dark { rgb(0x9aa4b8) } else { rgb(0x526075) };
    let card_bg = if dark {
        rgba(0x171b249e)
    } else {
        rgba(0xffffffb8)
    };
    let border_col = if dark {
        rgba(0xffffff1a)
    } else {
        rgba(0x0f172a18)
    };
    let row_active_bg = if dark {
        rgba(0x6366f13a)
    } else {
        rgba(0x4f46e522)
    };
    let row_hover_bg = if dark {
        rgba(0xffffff12)
    } else {
        rgba(0x0f172a0c)
    };

    let (
        fluid_enabled,
        fluid_surface,
        legacy_summary,
        active_filter,
        list_rows,
        active_track_id,
        tx,
    ) = {
        let ctrl = ctrl_arc.lock().expect("controller lock");
        (
            ctrl.fluid_enabled,
            ctrl.fluid_surface.clone(),
            ctrl.legacy_sync_summary.clone(),
            ctrl.active_filter,
            Arc::clone(&ctrl.display_rows),
            shell_model.playback.track_id.clone(),
            ctrl.event_queue.clone(),
        )
    };

    let mut wrapper = div().relative().size_full().overflow_hidden();

    if fluid_enabled {
        wrapper = wrapper.child(
            FluidBackdropView::new()
                .surface(fluid_surface)
                .animate(true)
                .size_full()
                .absolute()
                .inset_0(),
        );
    }

    let preset_buttons: Vec<BohrButton> = BUILT_IN_THEME_PRESET_IDS
        .iter()
        .map(|&preset| {
            let q_p = tx.clone();
            let active = shell_model.preset_id == preset;
            BohrButton::new(
                SharedString::from(format!("preset-{}", preset.as_str())),
                preset_display_label(preset),
            )
            .size(BohrButtonSize::Sm)
            .variant(if active {
                BohrButtonVariant::Primary
            } else {
                BohrButtonVariant::Soft
            })
            .active(active)
            .on_click(move |_, _, _| {
                push_preview_event(&q_p, PreviewEvent::SelectPreset(preset));
            })
        })
        .collect();

    let filter_buttons: Vec<BohrButton> = [
        TrackFilter::All,
        TrackFilter::HiRes,
        TrackFilter::Lossless,
        TrackFilter::Favorites,
    ]
    .into_iter()
    .map(|filter| {
        let q_f = tx.clone();
        let active = active_filter == filter;
        BohrButton::new(
            SharedString::from(format!("filter-{}", filter.label())),
            filter.label(),
        )
        .size(BohrButtonSize::Sm)
        .variant(if active {
            BohrButtonVariant::Primary
        } else {
            BohrButtonVariant::Ghost
        })
        .active(active)
        .on_click(move |_, _, _| {
            push_preview_event(&q_f, PreviewEvent::SelectFilter(filter));
        })
    })
    .collect();

    let q_tone = tx.clone();
    let q_fluid = tx.clone();
    let q_mode = tx.clone();

    let count = list_rows.len();
    let song_list = uniform_list("preview-song-list", count, move |range, _win, _app| {
        range
            .map(|pos| {
                let row = &list_rows[pos];
                let playing = active_track_id.as_deref() == Some(row.id.as_str());
                let q_click = tx.clone();
                let dur_text = format_mm_ss(row.duration);
                let subtitle = if row.album.is_empty() {
                    row.artist.clone()
                } else if row.artist.is_empty() {
                    row.album.clone()
                } else {
                    format!("{} · {}", row.artist, row.album)
                };
                div()
                    .id(SharedString::from(format!("track-row-{}", row.pos)))
                    .h(px(44.0))
                    .w_full()
                    .px(px(14.0))
                    .rounded(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .when(playing, |s| s.bg(row_active_bg))
                    .hover(|s| s.bg(row_hover_bg))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        push_preview_event(&q_click, PreviewEvent::PlayTrackIndex(pos));
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .w(px(32.0))
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if playing {
                                        "▶".to_owned()
                                    } else {
                                        format!("{}", row.pos + 1)
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .text_color(ink)
                                            .truncate()
                                            .child(row.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .truncate()
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(if row.is_hi_res {
                                        rgba(0xf59e0b2e)
                                    } else {
                                        rgba(0xffffff14)
                                    })
                                    .text_size(px(11.0))
                                    .text_color(if row.is_hi_res { rgb(0xfbbf24) } else { muted })
                                    .child(row.badge.clone()),
                            )
                            .child(
                                div()
                                    .w(px(44.0))
                                    .text_right()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(dur_text),
                            ),
                    )
            })
            .collect()
    })
    .flex_1()
    .w_full()
    .min_h(px(0.0));

    let body = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .px(px(24.0))
        .pt(px(geom.frame.scroll_caption_top_padding))
        .pb(px(geom.player_bar.bottom_clearance_px + 12.0))
        .child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(14.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_col)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(17.0))
                                        .text_color(ink)
                                        .child(shell_model.active_route_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child(legacy_summary),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    BohrButton::new(
                                        "btn-toggle-tone",
                                        if dark { "Theme: Dark" } else { "Theme: Light" },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(
                                        move |_, _, _| {
                                            push_preview_event(&q_tone, PreviewEvent::ToggleTone);
                                        },
                                    ),
                                )
                                .child(
                                    BohrButton::new(
                                        "btn-toggle-fluid",
                                        if fluid_enabled {
                                            "Fluid DX11: On"
                                        } else {
                                            "Fluid DX11: Off"
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(if fluid_enabled {
                                        BohrButtonVariant::Primary
                                    } else {
                                        BohrButtonVariant::Secondary
                                    })
                                    .on_click(
                                        move |_, _, _| {
                                            push_preview_event(&q_fluid, PreviewEvent::ToggleFluid);
                                        },
                                    ),
                                )
                                .child(
                                    BohrButton::new(
                                        "btn-bar-mode",
                                        format!("Bar: {:?}", shell_model.player_bar_mode),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(
                                        move |_, _, _| {
                                            push_preview_event(
                                                &q_mode,
                                                PreviewEvent::CyclePlayerBarMode,
                                            );
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .children(preset_buttons),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_col)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .children(filter_buttons),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(format!("{count} track(s) · click any row to play")),
                        ),
                )
                .child(song_list),
        );

    wrapper.child(body).into_any_element()
}

fn load_library_tracks(core: &AppCore) -> (usize, Vec<TrackRecord>) {
    let Ok(snap) = query_window_snapshot(core.db(), &LibraryQuery::default()) else {
        return (0, Vec::new());
    };
    let total = snap.total;
    let target = total.min(MAX_HYDRATED_TRACKS);
    let reader = LibraryPagedReader::new(4);
    let mut tracks = Vec::with_capacity(target);
    let mut offset = 0;
    while offset < target {
        let count = (target - offset).min(HYDRATE_PAGE_SIZE);
        match reader.hydrate_window(core.db(), &snap, offset, count) {
            Ok(page) if !page.items.is_empty() => {
                offset += page.items.len();
                tracks.extend(page.items);
            }
            _ => break,
        }
    }
    (total, tracks)
}

fn infer_codec_label(track: &TrackRecord) -> String {
    if !track.codec.trim().is_empty() {
        return track.codec.trim().to_owned();
    }
    Path::new(&track.file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.trim().to_ascii_uppercase())
        .filter(|ext| !ext.is_empty())
        .unwrap_or_else(|| "PCM".to_owned())
}

fn format_track_spec_badge(track: &TrackRecord) -> String {
    let codec = infer_codec_label(track);
    match (track.sample_rate, track.bits_per_sample) {
        (Some(sr), Some(bd)) => format!("{codec} · {:.1}k/{bd}b", sr as f64 / 1000.0),
        (Some(sr), None) => format!("{codec} · {:.1}k", sr as f64 / 1000.0),
        _ => codec,
    }
}

fn resolve_cover_path_in_dirs(
    cover_ref: &str,
    local_cover_cache_dir: &Path,
    legacy_userdata_dir: Option<&Path>,
) -> Option<PathBuf> {
    let file_name = cover_ref.strip_prefix("cover://").unwrap_or(cover_ref);
    if file_name.is_empty() {
        return None;
    }
    let local_cover = local_cover_cache_dir.join(file_name);
    if local_cover.is_file() {
        return Some(local_cover);
    }
    if let Some(legacy) = legacy_userdata_dir {
        let music_cover = legacy
            .join("music-cache")
            .join("cover-cache")
            .join(file_name);
        if music_cover.is_file() {
            return Some(music_cover);
        }
        let legacy_cover = legacy.join("cover-cache").join(file_name);
        if legacy_cover.is_file() {
            return Some(legacy_cover);
        }
    }
    None
}

fn preview_runtime_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir)
}

fn preset_display_label(preset: BuiltInThemePresetId) -> &'static str {
    match preset {
        BuiltInThemePresetId::TwilightEchoDefault => "Default",
        BuiltInThemePresetId::AuroraReference => "Aurora",
        BuiltInThemePresetId::ObsidianGlass => "Obsidian Glass",
        BuiltInThemePresetId::PaperLight => "Paper Light",
        BuiltInThemePresetId::NeonGradient => "Neon Gradient",
        BuiltInThemePresetId::StudioSplit => "Studio Split",
        BuiltInThemePresetId::ZenMinimal => "Zen Minimal",
    }
}

fn to_shell_play_mode(mode: PlaybackOrderMode) -> PlayModeKind {
    match mode {
        PlaybackOrderMode::Sequential => PlayModeKind::Sequential,
        PlaybackOrderMode::ListLoop => PlayModeKind::ListLoop,
        PlaybackOrderMode::Repeat => PlayModeKind::RepeatOne,
        PlaybackOrderMode::Shuffle => PlayModeKind::Shuffle,
        PlaybackOrderMode::Heart => PlayModeKind::Heart,
    }
}

fn tone_tag(tone: MaterialTone) -> &'static str {
    match tone {
        MaterialTone::Light => "light",
        MaterialTone::Dark => "dark",
    }
}

fn deterministic_accent_hex(key: &str) -> String {
    const PALETTE: &[&str] = &[
        "#6366f1", "#0ea5e9", "#10b981", "#f43f5e", "#f59e0b", "#8b5cf6", "#06b6d4",
    ];
    let mut hash = 5381usize;
    for b in key.as_bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(usize::from(*b));
    }
    PALETTE[hash % PALETTE.len()].to_owned()
}

fn path_to_file_url(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if raw.starts_with('/') {
        format!("file://{raw}")
    } else {
        format!("file:///{raw}")
    }
}

fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn write_preview_demo_wav(path: &Path, duration_seconds: f64) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let sample_rate = 44_100u32;
    let channels = 2u16;
    let bits_per_sample = 16u16;
    let frames = (duration_seconds * f64::from(sample_rate)).round() as u32;
    let data_bytes = frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let riff_size = 36 + data_bytes;

    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_size.to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&channels.to_le_bytes())?;
    f.write_all(&sample_rate.to_le_bytes())?;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    f.write_all(&byte_rate.to_le_bytes())?;
    f.write_all(&block_align.to_le_bytes())?;
    f.write_all(&bits_per_sample.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;

    let mut pcm = Vec::with_capacity(data_bytes as usize);
    for i in 0..frames {
        let t = f64::from(i) / f64::from(sample_rate);
        let env = (1.0 - (t / duration_seconds) * 0.4) * 0.25;
        let chord = (2.0 * std::f64::consts::PI * 261.63 * t).sin()
            + 0.7 * (2.0 * std::f64::consts::PI * 329.63 * t).sin()
            + 0.6 * (2.0 * std::f64::consts::PI * 392.00 * t).sin();
        let sample = (chord * env * 6_000.0).clamp(-32767.0, 32767.0).round() as i16;
        let bytes = sample.to_le_bytes();
        pcm.extend_from_slice(&bytes);
        pcm.extend_from_slice(&bytes);
    }
    f.write_all(&pcm)?;
    f.flush()
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    gpui_platform::application().run(move |cx: &mut App| {
        gpui_tokio::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(
            None,
            size(px(WINDOW_DEFAULT_WIDTH), px(WINDOW_DEFAULT_HEIGHT)),
            cx,
        );
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Twilight Echo GPUI — Live Preview".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                app_owns_titlebar_drag: true,
                is_resizable: true,
                is_minimizable: true,
                window_background: WindowBackgroundAppearance::Blurred,
                window_min_size: Some(size(px(760.0), px(692.0))),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| LivePreviewRoot::new(window, cx)),
        )
        .expect("failed to open Twilight Echo GPUI preview window");

        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(codec: &str, file_name: &str, sr: Option<i64>, bd: Option<i64>) -> TrackRecord {
        TrackRecord {
            rowid_seq: 1,
            id: "t-1".to_owned(),
            file_key: "fk-1".to_owned(),
            version: 1,
            source: "local".to_owned(),
            source_track_id: None,
            logical_track_key: "lk-1".to_owned(),
            recording_key: "rk-1".to_owned(),
            recording_version_hint: String::new(),
            album_key: "ak-1".to_owned(),
            title: "Test Track".to_owned(),
            artist: "Test Artist".to_owned(),
            album: "Test Album".to_owned(),
            album_artist: "Test Artist".to_owned(),
            genre: String::new(),
            composer: String::new(),
            year: None,
            release_date: None,
            track_number: None,
            disc_number: None,
            duration: 185.0,
            sample_rate: sr,
            bits_per_sample: bd,
            channels: Some(2),
            bitrate: None,
            codec: codec.to_owned(),
            is_lossless: true,
            is_hi_res: false,
            cue_sheet_key: None,
            cue_track_no: None,
            cue_start_sec: None,
            cue_end_sec: None,
            sacd_iso_track: None,
            portable_path: String::new(),
            dir_path: String::new(),
            file_name: file_name.to_owned(),
            cover_ref: None,
            cover_source: None,
            lyrics_path: None,
            index_letter: "#".to_owned(),
            added_at: 0,
            updated_at: 0,
            play_count: 0,
            last_played_at: 0,
            is_favorite: false,
            rating_steps: None,
        }
    }

    #[test]
    fn codec_and_badge_fall_back_to_file_extension() {
        let tr = sample_track("", "01 - Track.flac", Some(96_000), Some(24));
        assert_eq!(infer_codec_label(&tr), "FLAC");
        assert_eq!(format_track_spec_badge(&tr), "FLAC · 96.0k/24b");

        let explicit = sample_track("ALAC", "song.m4a", Some(44_100), None);
        assert_eq!(format_track_spec_badge(&explicit), "ALAC · 44.1k");
    }

    #[test]
    fn resolve_cover_checks_music_cache_subdir_in_legacy_userdata() {
        let root = std::env::temp_dir().join(format!("twilight-preview-cov-{}", now_epoch_ms()));
        let local_cache = root.join("local-cache");
        let legacy_user = root.join("legacy-appdata");
        let music_cov = legacy_user.join("music-cache").join("cover-cache");
        fs::create_dir_all(&local_cache).expect("create local cache");
        fs::create_dir_all(&music_cov).expect("create legacy music cover cache");

        let hash_file = music_cov.join("abc123.jpg");
        fs::write(&hash_file, b"fake-jpeg").expect("write cover fixture");

        let resolved =
            resolve_cover_path_in_dirs("cover://abc123.jpg", &local_cache, Some(&legacy_user));
        assert_eq!(resolved.as_deref(), Some(hash_file.as_path()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn demo_wav_generator_writes_valid_riff_header() {
        let wav_path =
            std::env::temp_dir().join(format!("twilight-preview-demo-{}.wav", now_epoch_ms()));
        let _ = fs::remove_file(&wav_path);
        write_preview_demo_wav(&wav_path, 0.25).expect("write wav");
        let bytes = fs::read(&wav_path).expect("read wav");
        assert!(bytes.starts_with(b"RIFF"));
        assert_eq!(&bytes[8..12], b"WAVE");
        assert!(bytes.len() > 44);
        let _ = fs::remove_file(&wav_path);
    }
}
