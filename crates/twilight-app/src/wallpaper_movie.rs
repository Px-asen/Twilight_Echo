//! Wallpaper playback & bridge host:
//! 1. Local QuickJS `video` `Clip` playback via Media Foundation `IMFSourceReader` (`MvFrameCursor` -> `MvVideoSurface`).
//! 2. Wallpaper Engine v5 loopback HTTP bridge (`http://127.0.0.1:3100` / `TWILIGHT_WE_BRIDGE_URL`)
//!    supporting `web` and `scene` modes via isolated WebView2 (`CapturePreview` -> `MvVideoSurface`
//!    plus interactive `WS_CHILD` HWND mode), `16:9` scene cover crop, `ClampedWallpaperLayout`,
//!    bi-directional `mini-cover` / `playback-bg` toggles with optimistic rollback, and
//!    `PlayingMusicView` backdrop enforcement.
//! The shared player projection is also used by existing native experiences.

#[path = "webview_experience.rs"]
pub(super) mod webview_experience;
#[path="wallpaper_native_page.rs"]
pub(super) mod native_page;

use super::*;
use std::{
    cell::RefCell,
    sync::{
        Condvar,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
#[cfg(windows)]
use std::os::windows::fs::FileExt;
#[cfg(unix)]
use std::os::unix::fs::FileExt;

use gpui::{Hsla, SurfaceRgbaFrame, rgba};
use twilight_core::twilight_plugins::runtime::wallpaper::Clip;
use twilight_gpu_fx::mv_video::{
    MvDecodedPixels, WallpaperFit as FxWallpaperFit, WallpaperPresentation,
};
use twilight_gpu_fx::{MvDisplayMode, MvFrameCursor, MvReadAt, MvVideoDecoder, MvVideoSurface};
use twilight_ui::workspaces::appearance_workspace::{
    WallpaperCoverageToggle, take_wallpaper_coverage_toggles,
};
use twilight_win32::wallpaper_engine::{
    ClampedWallpaperLayout, WALLPAPER_ENGINE_API_BASE, WALLPAPER_POLL_INTERVAL_MS,
    WallpaperControlResult, WallpaperEngineBridge, WallpaperEngineState, WallpaperFit,
    WallpaperKind, WallpaperQuality, WallpaperServiceTracker, clamp_mini_player_quality,
    clamp_mini_scene_fps,
};
use twilight_win32::webview_host::{
    WallpaperWebViewCommand, WallpaperWebViewEvent, WallpaperWebViewHandle, WallpaperWebViewSpec,
    compute_scene_cover_rect, default_wallpaper_sandbox_policy, find_current_thread_main_window,
    is_webview2_available, spawn_wallpaper_webview, wallpaper_scene_raster_size,
};

struct Local(Clip, u64);
impl MvReadAt for Local {
    fn byte_len(&self) -> u64 {
        self.1
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> std::io::Result<usize> {
        #[cfg(windows)]
        { self.0.file.seek_read(buffer, offset) }
        #[cfg(unix)]
        { self.0.file.read_at(buffer, offset) }
    }
}

#[derive(Default)]
struct Control {
    paused: bool,
    stop: bool,
    problem: Option<String>,
}

pub(super) struct Player {
    pub(super) id: String,
    source_file: Arc<std::fs::File>,
    pub(super) surface: Arc<MvVideoSurface>,
    pub(super) frames: Arc<AtomicU64>,
    seen: u64,
    layout: Option<twilight_core::twilight_plugins::runtime::wallpaper::VideoLayout>,
    control: Arc<(Mutex<Control>, Condvar)>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.control.0.lock().unwrap().stop = true;
        self.control.1.notify_one()
    }
}

impl Player {
    fn open(clip: Clip) -> Self {
        let surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Wallpaper));
        let dst = surface.clone();
        let control = Arc::new((
            Mutex::new(Control {
                paused: clip.paused,
                ..Default::default()
            }),
            Condvar::new(),
        ));
        let state = control.clone();
        let frames = Arc::new(AtomicU64::new(0));
        let cnt = frames.clone();
        let id = clip.id.clone();
        let source_file = clip.file.clone();
        std::thread::spawn(move || {
            let work = (|| -> anyhow::Result<()> {
                let len = clip.file.metadata()?.len();
                let source = Arc::new(Local(clip, len));
                let mut cursor = MvFrameCursor::new(MvVideoDecoder::open_stream(source, None)?);
                let duration = cursor.duration_seconds();
                anyhow::ensure!(duration > 0., "视频缺少有效时长");
                let mut elapsed = 0.;
                let mut last = None;
                loop {
                    let mut st = state.0.lock().unwrap();
                    if st.stop {
                        return Ok(());
                    }
                    if st.paused && last.is_some() {
                        drop(state.1.wait_while(st, |s| s.paused && !s.stop).unwrap());
                        continue;
                    }
                    drop(st);
                    let started = Instant::now();
                    let t = elapsed % duration;
                    let f = cursor
                        .frame_at(t)?
                        .ok_or_else(|| anyhow::anyhow!("视频没有可显示的画面"))?;
                    if last != Some(f.pts_seconds) {
                        dst.set_picture(Some(f.pixels.clone()));
                        cnt.fetch_add(1, Ordering::Release);
                        last = Some(f.pts_seconds)
                    }
                    st = state.0.lock().unwrap();
                    if st.stop {
                        return Ok(());
                    }
                    let _ = state
                        .1
                        .wait_timeout_while(st, Duration::from_millis(33), |s| !s.paused && !s.stop)
                        .unwrap();
                    elapsed += started.elapsed().as_secs_f64();
                }
            })();
            if work.is_err() {
                state.0.lock().unwrap().problem =
                    Some("无法读取壁纸视频：当前系统解码器不支持该视频或文件已损坏。".into());
            }
        });
        Self {
            id,
            source_file,
            surface,
            frames,
            control,
            seen: 0,
            layout: None,
        }
    }
}

// ============================================================================
// Wallpaper Engine HTTP Bridge + Web/Scene WebView2 State
// ============================================================================

struct ToggleAck {
    action: &'static str,
    prev_value: bool,
    target_value: bool,
    result: Result<WallpaperControlResult, String>,
}

struct BridgeRuntimeState {
    base_url: String,
    tracker: WallpaperServiceTracker,
    last_state: Option<WallpaperEngineState>,
    poll_in_flight: bool,
    next_poll_at: Instant,
    poll_rx: Option<mpsc::Receiver<Result<WallpaperEngineState, String>>>,
    toggle_in_flight: bool,
    toggle_rx: Option<mpsc::Receiver<ToggleAck>>,
    confirmed_mini_cover: bool,
    confirmed_playback_bg: bool,
    webview: Option<ActiveWebWallpaper>,
    applied_playing_ink: bool,
    prev_page_background_ink: Option<Option<(Hsla, Hsla)>>,
    suppressed_for_playback_bg: bool,
    was_suppressed_for_playback_bg: bool,
    just_unsuppressed: bool,
    mini_quality_cap: WallpaperQuality,
    mini_scene_fps_cap: u32,
}

struct ActiveWebWallpaper {
    id: String,
    url: String,
    kind_scene: bool,
    interactive: bool,
    paused: bool,
    visible: bool,
    layout: ClampedWallpaperLayout,
    quality: WallpaperQuality,
    last_bounds: (i32, i32, i32, i32),
    surface: Arc<MvVideoSurface>,
    has_frame: bool,
    decode_tx: Option<mpsc::SyncSender<Vec<u8>>>,
    decode_rx: mpsc::Receiver<(u32, u32, Arc<[u8]>)>,
    handle: WallpaperWebViewHandle,
}

impl Drop for ActiveWebWallpaper {
    fn drop(&mut self) {
        self.decode_tx.take();
        self.handle.close();
    }
}

impl ActiveWebWallpaper {
    /// The newest decoded picture: width, height, pixels and whether they are BGRA.
    fn latest_pixels(&self) -> Option<(u32, u32, Arc<[u8]>, bool)> {
        let decoded = self.decode_rx.try_iter().last().map(|(w, h, pixels)| (w, h, pixels, false));
        // The interface shows an interactive page itself; the wallpaper keeps its last picture.
        #[cfg(unix)]
        if !self.interactive && let Some(frame) = self.handle.take_frame() {
            return Some((frame.width, frame.height, frame.bgra, true));
        }
        decoded
    }
}

fn spawn_png_decoder_worker() -> (mpsc::SyncSender<Vec<u8>>, mpsc::Receiver<(u32, u32, Arc<[u8]>)>) {
    let (in_tx, in_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let (out_tx, out_rx) = mpsc::sync_channel::<(u32, u32, Arc<[u8]>)>(1);
    std::thread::Builder::new()
        .name("TwilightWallpaperPngDecode".into())
        .spawn(move || {
            while let Ok(png_bytes) = in_rx.recv() {
                if let Ok(img) =
                    image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
                {
                    let rgba_img = img.into_rgba8();
                    let (w, h) = rgba_img.dimensions();
                    let pixels: Arc<[u8]> = Arc::from(rgba_img.into_raw());
                    let _ = out_tx.try_send((w, h, pixels));
                }
            }
        })
        .ok();
    (in_tx, out_rx)
}

impl Default for BridgeRuntimeState {
    fn default() -> Self {
        let base_url = std::env::var("TWILIGHT_WE_BRIDGE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| WALLPAPER_ENGINE_API_BASE.to_string());
        Self {
            base_url,
            tracker: WallpaperServiceTracker::default(),
            last_state: None,
            poll_in_flight: false,
            next_poll_at: Instant::now(),
            poll_rx: None,
            toggle_in_flight: false,
            toggle_rx: None,
            confirmed_mini_cover: true,
            confirmed_playback_bg: true,
            webview: None,
            applied_playing_ink: false,
            prev_page_background_ink: None,
            suppressed_for_playback_bg: false,
            was_suppressed_for_playback_bg: false,
            just_unsuppressed: false,
            mini_quality_cap: WallpaperQuality::P720,
            mini_scene_fps_cap: 30,
        }
    }
}

thread_local! {
    static WE_BRIDGE: RefCell<BridgeRuntimeState> = RefCell::new(BridgeRuntimeState::default());
}

fn kind_label(kind: Option<WallpaperKind>, scene: bool) -> &'static str {
    if scene {
        return "scene";
    }
    match kind {
        Some(WallpaperKind::Video) => "video",
        Some(WallpaperKind::Scene) => "scene",
        Some(WallpaperKind::Web) => "web",
        Some(WallpaperKind::Application) => "application",
        _ => "",
    }
}

fn to_fx_presentation(
    layout: &ClampedWallpaperLayout,
    quality: WallpaperQuality,
) -> WallpaperPresentation {
    let fx_fit = match layout.fit {
        WallpaperFit::Cover => FxWallpaperFit::Cover,
        WallpaperFit::Contain => FxWallpaperFit::Contain,
        WallpaperFit::Fill => FxWallpaperFit::Fill,
    };
    let raster_height = match quality {
        WallpaperQuality::P720 => 720,
        WallpaperQuality::P1080 => 1080,
        WallpaperQuality::Original => 0,
    };
    WallpaperPresentation {
        fit: fx_fit,
        darkening: (layout.scrim as f32 / 100.0).clamp(0.0, 0.8),
        x: layout.offset_x as f32 / 100.0,
        y: layout.offset_y as f32 / 100.0,
        z: layout.offset_z as f32,
        zoom: (layout.zoom as f32 / 100.0).clamp(0.5, 2.0),
        raster_height,
    }
}

fn compute_wallpaper_bounds(
    content_x: f32,
    content_y: f32,
    content_w: f32,
    content_h: f32,
    fit: WallpaperFit,
    kind_scene: bool,
) -> (i32, i32, i32, i32) {
    if kind_scene {
        let (sx, sy, sw, sh) = compute_scene_cover_rect(content_w, content_h, fit);
        (
            (content_x + sx).round() as i32,
            (content_y + sy).round() as i32,
            sw.round().max(1.0) as i32,
            sh.round().max(1.0) as i32,
        )
    } else {
        (
            content_x.round() as i32,
            content_y.round() as i32,
            content_w.round().max(1.0) as i32,
            content_h.round().max(1.0) as i32,
        )
    }
}

fn should_attach_wallpaper_surface(
    suppressed: bool,
    has_frame: bool,
    frame_or_layout_updated: bool,
    just_unsuppressed: bool,
    shell_missing: bool,
) -> bool {
    !suppressed && has_frame && (frame_or_layout_updated || just_unsuppressed || shell_missing)
}

fn should_sync_poll_toggles(
    toggle_in_flight: bool,
    ui_mini_cover: bool,
    confirmed_mini_cover: bool,
    ui_playback_bg: bool,
    confirmed_playback_bg: bool,
) -> bool {
    !toggle_in_flight
        && ui_mini_cover == confirmed_mini_cover
        && ui_playback_bg == confirmed_playback_bg
}

fn reconcile_playing_ink(
    current_ink: &mut Option<(Hsla, Hsla)>,
    saved_prev: &mut Option<Option<(Hsla, Hsla)>>,
    applied: &mut bool,
    enable_ink: bool,
) -> bool {
    let we_ink: (Hsla, Hsla) = (Hsla::white(), rgba(0xffffffb3).into());
    if enable_ink {
        if !*applied {
            *saved_prev = Some(*current_ink);
            *applied = true;
        } else if *current_ink != Some(we_ink) {
            *saved_prev = Some(*current_ink);
        }
        if *current_ink != Some(we_ink) {
            *current_ink = Some(we_ink);
            return true;
        }
        false
    } else if *applied {
        *applied = false;
        let prev = saved_prev.take().unwrap_or(None);
        if *current_ink == Some(we_ink) && *current_ink != prev {
            *current_ink = prev;
            return true;
        }
        false
    } else {
        false
    }
}

impl TwilightDesktopApp {
    pub(super) fn tick_wallpaper_movie(&mut self, cx: &mut Context<Self>) {
        if !self.is_tour_mode {
            self.sync_wallpaper_mini(cx);
            let local=self.runtime.as_ref().and_then(|r|r.plugin_manager().wallpaper_page_snapshot()).flatten().is_some()||self.runtime.as_ref().and_then(|r|r.plugin_manager().wallpaper_snapshot()).flatten().is_some();
            if local {let toggles=take_wallpaper_coverage_toggles();if !toggles.is_empty(){let values:serde_json::Map<String,serde_json::Value>=toggles.into_iter().map(|v|match v{WallpaperCoverageToggle::MiniCover(v)=>("miniCover".into(),v.into()),WallpaperCoverageToggle::PlaybackBg(v)=>("playbackBg".into(),v.into())}).collect();if let Some(rt)=self.runtime.clone(){gpui_tokio::Tokio::spawn(cx,async move{let _=rt.invoke_plugin_command(twilight_core::twilight_plugins::runtime::wallpaper::ID,"we.appearance.coverage",&[values.into()]).await;}).detach();}}}
            if native_page::tick(self,cx) {
                self.plugins_domain.wallpaper=None;
                #[cfg(target_os="linux")]
                self.sync_wallpaper_page(cx);
                return;
            }
            if let Some(clip)=self.runtime.as_ref().and_then(|r|r.plugin_manager().wallpaper_snapshot()).flatten(){
                self.tick_local_video_coverage(&clip,cx);
            }else{self.tick_wallpaper_engine_bridge(cx);}
            #[cfg(target_os="linux")]
            self.sync_wallpaper_page(cx);
        }

        let Some(snap) = self
            .runtime
            .as_ref()
            .and_then(|r| r.plugin_manager().wallpaper_snapshot())
        else {
            return;
        };
        if self.plugins_domain.wallpaper.as_ref().map(|w| &w.id) != snap.as_ref().map(|w| &w.id)
            || self
                .plugins_domain
                .wallpaper
                .as_ref()
                .zip(snap.as_ref())
                .is_some_and(|(a, b)| !Arc::ptr_eq(&a.source_file, &b.file))
        {
            self.plugins_domain.wallpaper = snap.clone().map(Player::open);
            self.shell.update(cx, |s, cx| {
                s.wallpaper_video = None;
                cx.notify()
            });
        }
        let Some((player, clip)) = self.plugins_domain.wallpaper.as_mut().zip(snap) else {
            return;
        };
        let layout_changed = player.layout.as_ref() != Some(&clip.layout);
        if layout_changed {
            use twilight_gpu_fx::mv_video::{WallpaperFit, WallpaperPresentation};
            let l = &clip.layout;
            player.surface.set_wallpaper_layout(WallpaperPresentation {
                fit: match l.fit.as_str() {
                    "contain" => WallpaperFit::Contain,
                    "fill" => WallpaperFit::Fill,
                    _ => WallpaperFit::Cover,
                },
                darkening: l.scrim / 100.,
                x: l.offset_x / 100.,
                y: l.offset_y / 100.,
                z: l.offset_z,
                zoom: l.zoom / 100.,
                raster_height: match l.quality.as_str() {
                    "720" => 720,
                    "1080" => 1080,
                    _ => 0,
                },
            });
            player.layout = Some(l.clone());
        }
        let mut c = player.control.0.lock().unwrap();
        if c.paused != clip.paused {
            c.paused = clip.paused;
            player.control.1.notify_one()
        }
        let err = c.problem.take();
        drop(c);
        if let Some(err) = err {
            use super::plugins_controller::PLUGIN_OVERLAY_STORE;
            use twilight_shell::hub_pages::PluginModalState;
            let mut ov = PLUGIN_OVERLAY_STORE.write();
            if let Some(PluginModalState::Settings(m)) = &mut ov.active_modal
                && m.plugin_id == twilight_core::twilight_plugins::runtime::wallpaper::ID
            {
                m.error = Some(err.clone());
                m.notice = None
            }
            if let Ok(mut shared) = self.shared.lock() {
                shared.plugins.error = Some(err)
            }
            cx.notify();
            return;
        }
        let (suppressed, just_unsuppressed) = WE_BRIDGE.with(|cell| {
            let b = cell.borrow();
            (b.suppressed_for_playback_bg, b.just_unsuppressed)
        });
        let shell_missing = self.shell.read(cx).wallpaper_video.is_none();
        let n = player.frames.load(Ordering::Acquire);
        if should_attach_wallpaper_surface(
            suppressed,
            n > 0,
            layout_changed || player.seen != n,
            just_unsuppressed,
            shell_missing,
        ) {
            player.seen = n;
            let surface = player.surface.clone();
            self.shell.update(cx, |s, cx| {
                s.wallpaper_video = Some(surface);
                cx.notify()
            });
        }
    }

    fn tick_local_video_coverage(&mut self,clip:&Clip,cx:&mut Context<Self>){
        let playing=if let Ok(mut g)=self.shared.lock(){let playing=g.playing_page_open;let b=&mut g.appearance_workspace.background_customizer;b.wallpaper_active=true;b.wallpaper_kind_label="视频".into();b.mini_cover=clip.layout.mini_cover;b.playback_bg=clip.layout.playback_bg;playing}else{false};
        let suppressed=playing&&!clip.layout.playback_bg;
        WE_BRIDGE.with(|c|{let mut b=c.borrow_mut();b.webview=None;b.just_unsuppressed=b.suppressed_for_playback_bg&&!suppressed;b.suppressed_for_playback_bg=suppressed;let BridgeRuntimeState{prev_page_background_ink,applied_playing_ink,..}=&mut *b;
            self.playing_music.update(cx,|p,cx|{if reconcile_playing_ink(&mut p.stage.page_background_ink,prev_page_background_ink,applied_playing_ink,playing&&!suppressed){cx.notify()}});
        });
        if suppressed{self.shell.update(cx,|s,cx|{if s.wallpaper_video.take().is_some(){cx.notify()}});}
    }
    fn sync_wallpaper_mini(&self,cx:&mut Context<Self>){
        let Some(handle)=self.mini_player_win else{return};
        let video=self.plugins_domain.wallpaper.as_ref().filter(|v|v.layout.as_ref().is_some_and(|l|l.mini_cover)).map(|v|v.surface.clone());
        let surface=native_page::surface().or(video).or_else(||WE_BRIDGE.with(|c|{let b=c.borrow();b.webview.as_ref().filter(|w|w.has_frame&&b.confirmed_mini_cover).map(|w|w.surface.clone())}));
        let _=handle.update(cx,|mini,_,cx|{if mini.update_wallpaper(surface.as_ref()){cx.notify()}});
    }
    /// Lets the interface draw and drive the wallpaper page while the user works in it.
    #[cfg(target_os = "linux")]
    fn sync_wallpaper_page(&mut self, cx: &mut Context<Self>) {
        let view = native_page::interactive_view().or_else(|| {
            WE_BRIDGE.with(|cell| {
                let state = cell.borrow();
                state.webview.as_ref().filter(|w| w.interactive && w.visible).map(|w| w.handle.view().clone())
            })
        });
        let shown = self.shell.read(cx).wallpaper_page.as_ref().map(|(page, _)| page.clone());
        let current = match (&view, &shown) {
            (None, None) => true,
            (Some(view), Some(page)) => page.shows(view),
            _ => false,
        };
        if !current {
            self.shell.update(cx, |shell, cx| {
                shell.wallpaper_page =
                    view.map(|view| (twilight_shell::remote_page::RemotePage::new(view), cx.focus_handle()));
                cx.notify();
            });
        }
    }
    /// Moves the wallpaper page into the window while the user works in it, and back afterwards.
    #[cfg(target_os = "macos")]
    pub(super) fn sync_wallpaper_page(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        use twilight_win32::webview_host::NativePage;
        thread_local! {static SHOWN: RefCell<Option<Arc<NativePage>>> = const { RefCell::new(None) };}
        if self.is_tour_mode {
            return;
        }
        let page = native_page::interactive_page().or_else(|| {
            WE_BRIDGE.with(|cell| {
                let state = cell.borrow();
                state.webview.as_ref().filter(|w| w.interactive && w.visible).map(|w| w.handle.page().clone())
            })
        });
        let shown = SHOWN.with(|shown| shown.borrow().clone());
        if page.as_ref().map(|p| p.id()) == shown.as_ref().map(|p| p.id()) {
            return;
        }
        // The view has to leave the window before its host takes it back.
        self.shell.update(cx, |shell, cx| {
            shell.wallpaper_page = None;
            cx.notify();
        });
        if let Some(shown) = shown {
            shown.give_back();
        }
        let view = page.as_ref().and_then(|page| page.lend()).and_then(|view| {
            // SAFETY: The page was just taken out of its host's window, and the host leaves it
            // alone until it is given back above.
            unsafe { gpui::NativeView::new(view, window, cx) }
                .inspect_err(|error| tracing::warn!(%error, "interactive wallpaper cannot be shown"))
                .ok()
        });
        if let Some(view) = view {
            self.shell.update(cx, |shell, cx| {
                shell.wallpaper_page = Some(view);
                cx.notify();
            });
        }
        SHOWN.with(|shown| *shown.borrow_mut() = page);
    }
    fn tick_wallpaper_engine_bridge(&mut self, cx: &mut Context<Self>) {
        let mut need_notify = false;
        let quickjs_active = self.plugins_domain.wallpaper.is_some();

        let pending_toggles = take_wallpaper_coverage_toggles();
        if !pending_toggles.is_empty()
            && let Ok(mut g) = self.shared.lock()
        {
            let bc = &mut g.appearance_workspace.background_customizer;
            for toggle in pending_toggles {
                match toggle {
                    WallpaperCoverageToggle::MiniCover(v) => bc.mini_cover = v,
                    WallpaperCoverageToggle::PlaybackBg(v) => bc.playback_bg = v,
                }
            }
            bc.wallpaper_toggle_error = None;
            need_notify = true;
        }

        let (playing_page_open, ui_mini_cover, ui_playback_bg) = self
            .shared
            .lock()
            .ok()
            .map(|g| {
                (
                    g.playing_page_open,
                    g.appearance_workspace.background_customizer.mini_cover,
                    g.appearance_workspace.background_customizer.playback_bg,
                )
            })
            .unwrap_or((false, true, true));

        let geom = self.shell.read(cx).resolve_geometry();
        let content_rect = geom.content_rect;
        let shell_has_video = self.shell.read(cx).wallpaper_video.is_some();
        let mini_win_open = self.mini_player_win.is_some();

        let mut surface_to_attach: Option<Arc<MvVideoSurface>> = None;
        let mut clear_bridge_surface = false;
        let mut want_playing_ink = false;
        let mut prev_ink_snap: Option<Option<(Hsla, Hsla)>> = None;
        let mut applied_ink_snap = false;

        WE_BRIDGE.with(|cell| {
            let mut st = cell.borrow_mut();

            // 1. Drain completed background poll
            if let Some(rx) = st.poll_rx.as_ref()
                && let Ok(res) = rx.try_recv()
            {
                st.poll_rx = None;
                st.poll_in_flight = false;
                st.next_poll_at =
                    Instant::now() + Duration::from_millis(WALLPAPER_POLL_INTERVAL_MS);
                match res {
                    Ok(state) => {
                        st.tracker.record_success();
                        let next_kind = kind_label(state.kind, state.scene);
                        let sync_toggles = should_sync_poll_toggles(
                            st.toggle_in_flight,
                            ui_mini_cover,
                            st.confirmed_mini_cover,
                            ui_playback_bg,
                            st.confirmed_playback_bg,
                        );
                        if sync_toggles {
                            st.confirmed_mini_cover = state.mini_cover;
                            st.confirmed_playback_bg = state.playback_bg;
                        }
                        if let Ok(mut g) = self.shared.lock() {
                            let bc = &mut g.appearance_workspace.background_customizer;
                            let mut changed = !bc.wallpaper_bridge_available
                                || bc.wallpaper_active != state.active
                                || bc.wallpaper_kind_label != next_kind;
                            bc.wallpaper_bridge_available = true;
                            bc.wallpaper_active = state.active;
                            bc.wallpaper_kind_label = next_kind.to_string();
                            if sync_toggles {
                                if bc.mini_cover != state.mini_cover {
                                    bc.mini_cover = state.mini_cover;
                                    changed = true;
                                }
                                if bc.playback_bg != state.playback_bg {
                                    bc.playback_bg = state.playback_bg;
                                    changed = true;
                                }
                            }
                            if changed {
                                need_notify = true;
                            }
                        }
                        st.last_state = Some(state);
                    }
                    Err(_) => {
                        let went_offline = st.tracker.record_failure();
                        if went_offline {
                            st.last_state = None;
                            if st.webview.take().is_some() {
                                clear_bridge_surface = true;
                            }
                            if let Ok(mut g) = self.shared.lock() {
                                let bc = &mut g.appearance_workspace.background_customizer;
                                let changed = bc.wallpaper_bridge_available
                                    || bc.wallpaper_active
                                    || !bc.wallpaper_kind_label.is_empty();
                                bc.wallpaper_bridge_available = false;
                                bc.wallpaper_active = false;
                                bc.wallpaper_kind_label.clear();
                                if changed {
                                    need_notify = true;
                                }
                            }
                        }
                    }
                }
            }

            // 2. Drain completed toggle control POST
            if let Some(rx) = st.toggle_rx.as_ref()
                && let Ok(ack) = rx.try_recv()
            {
                st.toggle_rx = None;
                st.toggle_in_flight = false;
                match ack.result {
                    Ok(res) if res.ok => {
                        let (confirmed_mc, confirmed_pb) = if let Some(ref next_st) = res.state {
                            let mc = next_st.mini_cover;
                            let pb = next_st.playback_bg;
                            st.last_state = Some(next_st.clone());
                            (mc, pb)
                        } else if ack.action == "mini-cover" {
                            (ack.target_value, st.confirmed_playback_bg)
                        } else {
                            (st.confirmed_mini_cover, ack.target_value)
                        };
                        st.confirmed_mini_cover = confirmed_mc;
                        st.confirmed_playback_bg = confirmed_pb;
                        if let Ok(mut g) = self.shared.lock() {
                            let bc = &mut g.appearance_workspace.background_customizer;
                            bc.mini_cover = confirmed_mc;
                            bc.playback_bg = confirmed_pb;
                            bc.wallpaper_toggle_pending = false;
                            bc.wallpaper_toggle_error = None;
                        }
                    }
                    Ok(res) => {
                        let err_msg = res
                            .error
                            .unwrap_or_else(|| "壁纸桥接拒绝了设置请求".to_string());
                        if let Ok(mut g) = self.shared.lock() {
                            let bc = &mut g.appearance_workspace.background_customizer;
                            if ack.action == "mini-cover" {
                                bc.mini_cover = ack.prev_value;
                            } else {
                                bc.playback_bg = ack.prev_value;
                            }
                            bc.wallpaper_toggle_pending = false;
                            bc.wallpaper_toggle_error = Some(format!("设置失败：{err_msg}"));
                        }
                    }
                    Err(err) => {
                        if let Ok(mut g) = self.shared.lock() {
                            let bc = &mut g.appearance_workspace.background_customizer;
                            if ack.action == "mini-cover" {
                                bc.mini_cover = ack.prev_value;
                            } else {
                                bc.playback_bg = ack.prev_value;
                            }
                            bc.wallpaper_toggle_pending = false;
                            bc.wallpaper_toggle_error = Some(format!("设置失败：{err}"));
                        }
                    }
                }
                need_notify = true;
            }

            // 3. Detect UI toggles (`mini_cover` / `playback_bg`) and dispatch bridge POST
            if st.tracker.is_available() && !st.toggle_in_flight {
                let delta = if ui_mini_cover != st.confirmed_mini_cover {
                    Some(("mini-cover", st.confirmed_mini_cover, ui_mini_cover))
                } else if ui_playback_bg != st.confirmed_playback_bg {
                    Some(("playback-bg", st.confirmed_playback_bg, ui_playback_bg))
                } else {
                    None
                };
                if let Some((action, prev_val, next_val)) = delta {
                    st.toggle_in_flight = true;
                    if let Ok(mut g) = self.shared.lock() {
                        let bc = &mut g.appearance_workspace.background_customizer;
                        bc.wallpaper_toggle_pending = true;
                        bc.wallpaper_toggle_error = None;
                    }
                    let (tx, rx) = mpsc::sync_channel(1);
                    let base = st.base_url.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let res = async {
                            let bridge =
                                WallpaperEngineBridge::new(&base).map_err(|e| e.to_string())?;
                            bridge
                                .control(action, Some(next_val))
                                .await
                                .map_err(|e| e.to_string())
                        }
                        .await;
                        let _ = tx.send(ToggleAck {
                            action,
                            prev_value: prev_val,
                            target_value: next_val,
                            result: res,
                        });
                    })
                    .detach();
                    st.toggle_rx = Some(rx);
                    need_notify = true;
                }
            }

            // 4. Kick off periodic `/api/state` poll
            if !st.poll_in_flight && Instant::now() >= st.next_poll_at {
                st.poll_in_flight = true;
                let (tx, rx) = mpsc::sync_channel(1);
                let base = st.base_url.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = async {
                        let bridge =
                            WallpaperEngineBridge::new(&base).map_err(|e| e.to_string())?;
                        bridge.get_state().await.map_err(|e| e.to_string())
                    }
                    .await;
                    let _ = tx.send(res);
                })
                .detach();
                st.poll_rx = Some(rx);
            }

            // 5. Reconcile active Web / Scene WebView2 host
            let effective_playback_bg = ui_playback_bg;
            let effective_mini_cover = ui_mini_cover;
            let suppress_now = playing_page_open && !effective_playback_bg;
            let just_unsuppressed = st.was_suppressed_for_playback_bg && !suppress_now;
            st.suppressed_for_playback_bg = suppress_now;
            st.just_unsuppressed = just_unsuppressed;
            st.was_suppressed_for_playback_bg = suppress_now;

            let web_scene_state = st.last_state.as_ref().filter(|s| {
                s.active
                    && (s.scene || matches!(s.kind, Some(WallpaperKind::Web | WallpaperKind::Scene)))
            });

            if let Some(we) = web_scene_state.cloned() {
                if mini_win_open && effective_mini_cover {
                    st.mini_quality_cap = clamp_mini_player_quality(we.quality);
                    st.mini_scene_fps_cap = clamp_mini_scene_fps(None);
                }

                let kind_scene = we.scene || we.kind == Some(WallpaperKind::Scene);
                let interactive = we.interactive && !kind_scene && !suppress_now;
                let clamped = ClampedWallpaperLayout::from_state(&we);
                let effective_bounds = compute_wallpaper_bounds(
                    content_rect.x,
                    content_rect.y,
                    content_rect.width,
                    content_rect.height,
                    clamped.fit,
                    kind_scene,
                );
                let (rw, rh) = if kind_scene {
                    wallpaper_scene_raster_size(we.quality)
                } else {
                    (effective_bounds.2, effective_bounds.3)
                };
                let target_url = WallpaperEngineBridge::new(&st.base_url)
                    .map(|b| b.resolve_relative_url(&we.url))
                    .unwrap_or_else(|_| we.url.clone());

                let need_respawn = st
                    .webview
                    .as_ref()
                    .is_some_and(|cur| cur.id != we.id || cur.kind_scene != kind_scene);
                if need_respawn {
                    st.webview = None;
                    clear_bridge_surface = true;
                }

                if st.webview.is_none() && is_webview2_available() {
                    if let Ok(policy) =
                        default_wallpaper_sandbox_policy(&st.base_url, interactive, kind_scene)
                    {
                        let parent_hwnd = interactive
                            .then(find_current_thread_main_window)
                            .flatten();
                        let (spawn_w, spawn_h) = if kind_scene {
                            (rw, rh)
                        } else {
                            wallpaper_scene_raster_size(we.quality)
                        };
                        let spec = WallpaperWebViewSpec {
                            resources:None,properties:serde_json::Value::Null,
                            url: target_url.clone(),
                            policy,
                            layout: clamped.clone(),
                            width: spawn_w,
                            height: spawn_h,
                            capture_interval_ms: if mini_win_open && effective_mini_cover {
                                (1000 / st.mini_scene_fps_cap.max(1) as u64).max(33)
                            } else {
                                40
                            },
                            parent_hwnd,
                            child_bounds: effective_bounds,
                        };
                        if let Ok(handle) = spawn_wallpaper_webview(spec) {
                            let surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Wallpaper));
                            surface.set_wallpaper_layout(to_fx_presentation(&clamped, we.quality));
                            let (decode_tx, decode_rx) = spawn_png_decoder_worker();
                            st.webview = Some(ActiveWebWallpaper {
                                id: we.id.clone(),
                                url: target_url.clone(),
                                kind_scene,
                                interactive,
                                paused: we.paused,
                                visible: !suppress_now,
                                layout: clamped.clone(),
                                quality: we.quality,
                                last_bounds: effective_bounds,
                                surface,
                                has_frame: false,
                                decode_tx: Some(decode_tx),
                                decode_rx,
                                handle,
                            });
                        }
                    }
                }

                if let Some(active_web) = st.webview.as_mut() {
                    if active_web.url != target_url {
                        active_web.url = target_url.clone();
                        active_web
                            .handle
                            .send(WallpaperWebViewCommand::Navigate(target_url));
                    }
                    let quality_changed = active_web.quality != we.quality;
                    if active_web.layout != clamped || quality_changed {
                        active_web.layout = clamped.clone();
                        active_web.quality = we.quality;
                        active_web
                            .surface
                            .set_wallpaper_layout(to_fx_presentation(&clamped, we.quality));
                        active_web.handle.send(WallpaperWebViewCommand::SetLayout {
                            layout: clamped,
                            kind_scene,
                        });
                    }
                    if active_web.paused != we.paused {
                        active_web.paused = we.paused;
                        active_web
                            .handle
                            .send(WallpaperWebViewCommand::SetPaused(we.paused));
                    }
                    if active_web.interactive != interactive
                        || active_web.last_bounds != effective_bounds
                        || (kind_scene && quality_changed)
                    {
                        let parent_hwnd = interactive
                            .then(find_current_thread_main_window)
                            .flatten();
                        if active_web.interactive != interactive {
                            active_web.interactive = interactive;
                            active_web
                                .handle
                                .send(WallpaperWebViewCommand::SetInteractive {
                                    interactive,
                                    parent_hwnd,
                                    bounds: effective_bounds,
                                });
                        }
                        if active_web.last_bounds != effective_bounds
                            || (kind_scene && quality_changed)
                        {
                            active_web.last_bounds = effective_bounds;
                            active_web.handle.send(WallpaperWebViewCommand::SetBounds {
                                width: rw,
                                height: rh,
                                child_bounds: effective_bounds,
                            });
                        }
                    }
                    let desired_visible = !suppress_now;
                    if active_web.visible != desired_visible {
                        active_web.visible = desired_visible;
                        active_web
                            .handle
                            .send(WallpaperWebViewCommand::SetVisible(desired_visible));
                    }

                    // Drain WebView2 events, offloading PNG -> RGBA decode to background worker
                    let mut latest_png: Option<Vec<u8>> = None;
                    while let Some(ev) = active_web.handle.try_recv() {
                        match ev {
                            WallpaperWebViewEvent::FramePng { png_bytes, .. } => {
                                latest_png = Some(png_bytes);
                            }
                            WallpaperWebViewEvent::Error(err) => {
                                tracing::warn!(%err, "wallpaper WebView2 error");
                            }
                            WallpaperWebViewEvent::Ready | WallpaperWebViewEvent::Closed | WallpaperWebViewEvent::ExitInteraction | WallpaperWebViewEvent::Observed(_) => {}
                        }
                    }
                    if let Some(png_bytes) = latest_png
                        && let Some(tx) = &active_web.decode_tx
                    {
                        let _ = tx.try_send(png_bytes);
                    }

                    let latest = active_web.latest_pixels();
                    let got_new_frame = latest.is_some();
                    if let Some((w, h, pixels, is_bgra)) = latest {
                        active_web
                            .surface
                            .set_picture(Some(MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                                width: w,
                                height: h,
                                pixels,
                                is_bgra,
                                opacity: 1.0,
                                uv_origin: [0.0, 0.0],
                                uv_size: [1.0, 1.0],
                            })));
                        active_web.has_frame = true;
                    }
                    if !interactive
                        && should_attach_wallpaper_surface(
                            suppress_now,
                            active_web.has_frame,
                            got_new_frame,
                            just_unsuppressed,
                            !shell_has_video,
                        )
                    {
                        surface_to_attach = Some(active_web.surface.clone());
                    }
                }
            } else if st.webview.take().is_some() {
                clear_bridge_surface = true;
            }

            // 6. Enforce `playback_bg` on PlayingMusicView & AppShellView
            let any_wallpaper_active = quickjs_active
                || st.webview.as_ref().is_some_and(|w| w.has_frame || w.interactive);
            if suppress_now {
                clear_bridge_surface = true;
            }
            want_playing_ink =
                !suppress_now && playing_page_open && effective_playback_bg && any_wallpaper_active;
            prev_ink_snap = st.prev_page_background_ink;
            applied_ink_snap = st.applied_playing_ink;
        });

        if clear_bridge_surface {
            self.shell.update(cx, |s, cx| {
                if s.wallpaper_video.is_some() {
                    s.wallpaper_video = None;
                    cx.notify();
                }
            });
        } else if let Some(surface) = surface_to_attach {
            self.shell.update(cx, |s, cx| {
                s.wallpaper_video = Some(surface);
                cx.notify();
            });
        }

        if want_playing_ink || applied_ink_snap {
            self.playing_music.update(cx, |pm, cx| {
                if reconcile_playing_ink(
                    &mut pm.stage.page_background_ink,
                    &mut prev_ink_snap,
                    &mut applied_ink_snap,
                    want_playing_ink,
                ) {
                    cx.notify();
                }
            });
            WE_BRIDGE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.prev_page_background_ink = prev_ink_snap;
                st.applied_playing_ink = applied_ink_snap;
            });
        }

        if need_notify {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_bounds_keep_16_9_aspect_across_arbitrary_window_resizes() {
        for (vw, vh) in [(800.0, 800.0), (500.0, 1200.0), (2560.0, 720.0), (1920.0, 1080.0)] {
            let (x, y, w, h) =
                compute_wallpaper_bounds(220.0, 48.0, vw, vh, WallpaperFit::Cover, true);
            assert!(w > 0 && h > 0);
            let ratio = w as f32 / h as f32;
            assert!(
                (ratio - (16.0 / 9.0)).abs() < 0.02,
                "expected 16:9 ratio for ({vw}x{vh}), got ({w}x{h}) -> {ratio} at ({x},{y})"
            );
            assert!(w >= vw.round() as i32 - 1 && h >= vh.round() as i32 - 1);
        }

        // Non-scene `web` mode follows exact viewport rect
        assert_eq!(
            compute_wallpaper_bounds(220.0, 48.0, 800.0, 800.0, WallpaperFit::Cover, false),
            (220, 48, 800, 800)
        );
    }

    #[test]
    fn playing_ink_preserves_and_restores_custom_player_background_ink() {
        let custom_ink = (Hsla::black(), Hsla::black());
        let we_ink: (Hsla, Hsla) = (Hsla::white(), rgba(0xffffffb3).into());

        // Case 1: Pre-existing custom ink is saved, overridden to white, then restored exactly
        let mut ink = Some(custom_ink);
        let mut saved = None;
        let mut applied = false;
        assert!(reconcile_playing_ink(&mut ink, &mut saved, &mut applied, true));
        assert_eq!(ink, Some(we_ink));
        assert!(applied);
        assert_eq!(saved, Some(Some(custom_ink)));

        // Re-running while active is a no-op
        assert!(!reconcile_playing_ink(&mut ink, &mut saved, &mut applied, true));

        // Disabling restores custom_ink rather than clobbering to None
        assert!(reconcile_playing_ink(&mut ink, &mut saved, &mut applied, false));
        assert_eq!(ink, Some(custom_ink));
        assert!(!applied);
        assert_eq!(saved, None);

        // Case 2: No pre-existing ink (None) -> white -> restored to None
        let mut ink2 = None;
        let mut saved2 = None;
        let mut applied2 = false;
        assert!(reconcile_playing_ink(&mut ink2, &mut saved2, &mut applied2, true));
        assert_eq!(ink2, Some(we_ink));
        assert!(reconcile_playing_ink(&mut ink2, &mut saved2, &mut applied2, false));
        assert_eq!(ink2, None);
    }

    #[test]
    fn poll_sync_guard_prevents_clobbering_pending_or_unconfirmed_ui_toggles() {
        assert!(should_sync_poll_toggles(false, true, true, true, true));
        assert!(!should_sync_poll_toggles(true, true, true, true, true));
        assert!(!should_sync_poll_toggles(false, false, true, true, true));
        assert!(!should_sync_poll_toggles(false, true, true, false, true));
    }

    #[test]
    fn paused_wallpaper_reattaches_immediately_after_playback_bg_suppression() {
        // Active paused wallpaper with cached frame while suppressed stays detached
        assert!(!should_attach_wallpaper_surface(
            true,  // suppressed
            true,  // has_frame
            false, // frame_or_layout_updated (paused)
            false, // just_unsuppressed
            true,  // shell_missing
        ));

        // As soon as suppression ends (even while paused and frame_or_layout_updated == false),
        // it re-attaches via `just_unsuppressed` or `shell_missing`.
        assert!(should_attach_wallpaper_surface(
            false, // suppressed
            true,  // has_frame
            false, // paused: no new frame
            true,  // just_unsuppressed
            true,  // shell_missing
        ));
        assert!(should_attach_wallpaper_surface(
            false, // suppressed
            true,  // has_frame
            false, // paused: no new frame
            false, // subsequent tick still missing from shell
            true,  // shell_missing
        ));
        // Once attached and paused, steady-state ticks do not needlessly re-attach
        assert!(!should_attach_wallpaper_surface(
            false, // suppressed
            true,  // has_frame
            false, // paused
            false, // not just unsuppressed
            false, // already attached on shell
        ));
    }
}
