//! Catalog-backed web/scene/preview lifecycle. Owns the same background surface as video.
use super::*;
#[path = "wallpaper_native_mini.rs"]
mod mini;
use twilight_core::twilight_plugins::runtime::wallpaper::{ID, ORIGIN, Page};
use twilight_win32::webview_host::{WallpaperResourceResponse, WallpaperSandboxPolicy};

struct Active {
    page: Page,
    web: ActiveWebWallpaper,
    properties: serde_json::Value,
    frames: u64,
    observed: serde_json::Value,
    problem: Option<String>,
    #[cfg(debug_assertions)]
    last_png: Vec<u8>,
    #[cfg(debug_assertions)]
    frame_size: (u32, u32),
}
#[derive(Default)]
struct State {
    active: Option<Active>,
    failed: Option<String>,
    previous_ink: Option<Option<(Hsla, Hsla)>>,
    applied_ink: bool,
    #[cfg(debug_assertions)]
    parent: Option<isize>,
}
thread_local! {static LOCAL_PAGE:RefCell<State>=RefCell::new(State::default());}

#[cfg(debug_assertions)]
pub(crate) fn probe_parent(hwnd: isize) {
    LOCAL_PAGE.with(|c| c.borrow_mut().parent = Some(hwnd));
}
#[cfg(debug_assertions)]
pub(crate) fn probe_capture(path: &std::path::Path) -> anyhow::Result<()> {
    LOCAL_PAGE.with(|c| {
        let s = c.borrow();
        let a = s
            .active
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("wallpaper not active"))?;
        anyhow::ensure!(!a.last_png.is_empty(), "no browser frame");
        std::fs::write(path, &a.last_png)?;
        Ok(())
    })
}
#[cfg(debug_assertions)]
pub(crate) fn probe_command(command: WallpaperWebViewCommand) {
    LOCAL_PAGE.with(|c| {
        if let Some(a) = &c.borrow().active {
            a.web.handle.send(command);
        }
    });
}
#[cfg(debug_assertions)]
pub(crate) fn probe_snapshot() -> serde_json::Value {
    LOCAL_PAGE.with(|c|{let s=c.borrow();s.active.as_ref().map(|a|serde_json::json!({"id":a.page.id,"kind":a.page.kind,"frames":a.frames,"interactive":a.web.interactive,"paused":a.web.paused,"observed":a.observed,"error":a.problem})).unwrap_or(serde_json::Value::Null)})
}

fn layout(page: &Page) -> ClampedWallpaperLayout {
    let p = &page.layout;
    ClampedWallpaperLayout {
        fit: match p.fit.as_str() {
            "contain" => WallpaperFit::Contain,
            "fill" => WallpaperFit::Fill,
            _ => WallpaperFit::Cover,
        },
        scrim: p.scrim as f64,
        offset_x: p.offset_x as f64,
        offset_y: p.offset_y as f64,
        offset_z: p.offset_z as f64,
        zoom: p.zoom as f64,
    }
}
fn quality(page: &Page) -> WallpaperQuality {
    match page.layout.quality.as_str() {
        "720" => WallpaperQuality::P720,
        "1080" => WallpaperQuality::P1080,
        _ => WallpaperQuality::Original,
    }
}
fn presentation(page: &Page) -> WallpaperPresentation {
    let mut p = to_fx_presentation(&layout(page), quality(page));
    // Browser pages and preview images already fill their viewport; only scenes have a 16:9 raster.
    if page.kind != "scene" {
        p.fit = FxWallpaperFit::Fill;
    }
    p
}
#[cfg(target_os = "linux")]
pub(super) fn interactive_view() -> Option<Arc<twilight_win32::remote_view::RemoteView>> {
    LOCAL_PAGE.with(|cell| {
        let state = cell.borrow();
        let web = &state.active.as_ref()?.web;
        (web.interactive && web.visible).then(|| web.handle.view().clone())
    })
}
#[cfg(target_os = "macos")]
pub(super) fn interactive_page() -> Option<Arc<twilight_win32::webview_host::NativePage>> {
    LOCAL_PAGE.with(|cell| {
        let state = cell.borrow();
        let web = &state.active.as_ref()?.web;
        (web.interactive && web.visible).then(|| web.handle.page().clone())
    })
}
pub(super) fn surface() -> Option<Arc<MvVideoSurface>> {
    mini::surface()
}
#[cfg(debug_assertions)]
pub(crate) fn probe_mini() -> serde_json::Value {
    mini::probe_snapshot()
}
#[cfg(debug_assertions)]
pub(crate) fn probe_close() {
    LOCAL_PAGE.with(|c| *c.borrow_mut() = State::default());
    mini::probe_close();
}
pub(super) fn tick(app: &mut TwilightDesktopApp, cx: &mut Context<TwilightDesktopApp>) -> bool {
    let next = app
        .runtime
        .as_ref()
        .and_then(|rt| rt.plugin_manager().wallpaper_page_snapshot())
        .flatten();
    mini::tick(app, cx, next.as_ref());
    let mut handled = false;
    let mut surface = None;
    let mut clear = false;
    let mut error = None;
    let mut exit = false;
    LOCAL_PAGE.with(|cell| {
        let mut state = cell.borrow_mut();
        let Some(page) = next else {
            clear = state.active.take().is_some() || state.failed.take().is_some();
            if clear {
                if let Ok(mut g) = app.shared.lock() {
                    let b = &mut g.appearance_workspace.background_customizer;
                    b.wallpaper_active = false;
                    b.wallpaper_kind_label.clear();
                }
            }
            if state.applied_ink {
                app.playing_music.update(cx, |pm, cx| {
                    let State {
                        previous_ink,
                        applied_ink,
                        ..
                    } = &mut *state;
                    if reconcile_playing_ink(
                        &mut pm.stage.page_background_ink,
                        previous_ink,
                        applied_ink,
                        false,
                    ) {
                        cx.notify()
                    }
                });
            }
            return;
        };
        handled = true;
        // An explicitly chosen native wallpaper supersedes an optional external bridge instance.
        WE_BRIDGE.with(|c| {
            c.borrow_mut().webview = None;
        });
        let mut shared = app.shared.lock().unwrap();
        let playing = shared.playing_page_open;
        let bc = &mut shared.appearance_workspace.background_customizer;
        for toggle in take_wallpaper_coverage_toggles() {
            match toggle {
                WallpaperCoverageToggle::MiniCover(v) => bc.mini_cover = v,
                WallpaperCoverageToggle::PlaybackBg(v) => bc.playback_bg = v,
            }
        }
        bc.wallpaper_active = true;
        bc.wallpaper_kind_label = match page.kind.as_str() {
            "scene" => "场景",
            "web" => "网页",
            _ => "应用",
        }
        .into();
        bc.mini_cover = page.layout.mini_cover;
        bc.playback_bg = page.layout.playback_bg;
        let suppressed = playing && !bc.playback_bg;
        drop(shared);
        let rect = app.shell.read(cx).resolve_geometry().content_rect;
        let bounds = (
            rect.x as i32,
            rect.y as i32,
            rect.width.max(1.) as i32,
            rect.height.max(1.) as i32,
        );
        let scene = page.kind == "scene";
        let q = quality(&page);
        let l = layout(&page);
        let (rw, rh) = if scene {
            wallpaper_scene_raster_size(q)
        } else {
            (
                rect.width.max(1.).round() as i32,
                rect.height.max(1.).round() as i32,
            )
        };
        let interactive = page.interactive && !suppressed;
        let parent = if interactive {
            #[cfg(debug_assertions)]
            {
                state.parent.or_else(find_current_thread_main_window)
            }
            #[cfg(not(debug_assertions))]
            {
                find_current_thread_main_window()
            }
        } else {
            None
        };
        if state
            .active
            .as_ref()
            .is_some_and(|a| !Arc::ptr_eq(&a.page.resources, &page.resources))
        {
            state.active = None;
            state.failed = None;
            clear = true;
        }
        if state.failed.as_deref() != Some(&page.id) && state.active.is_none() {
            let resources = page.resources.clone();
            let props = page.properties();
            let spec = WallpaperWebViewSpec {
                url: page.url(),
                policy: WallpaperSandboxPolicy {
                    allowed_origin: ORIGIN.into(),
                    interactive,
                    muted: true,
                    kind_scene: scene,
                },
                layout: l.clone(),
                width: rw,
                height: rh,
                capture_interval_ms: if q == WallpaperQuality::Original {
                    33
                } else {
                    40
                },
                parent_hwnd: parent,
                child_bounds: bounds,
                properties: props.clone(),
                resources: Some(Arc::new(move |url, method, range| {
                    resources
                        .response(url, method, range)
                        .map(|r| WallpaperResourceResponse {
                            status: r.status,
                            headers: r.headers,
                            body: r.body,
                        })
                })),
            };
            match spawn_wallpaper_webview(spec) {
                Ok(handle) => {
                    let surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Wallpaper));
                    surface.set_wallpaper_layout(presentation(&page));
                    let (decode_tx, decode_rx) = spawn_png_decoder_worker();
                    if page.paused {
                        handle.send(WallpaperWebViewCommand::SetPaused(true));
                    }
                    state.active = Some(Active {
                        web: ActiveWebWallpaper {
                            id: page.id.clone(),
                            url: page.url(),
                            kind_scene: scene,
                            interactive,
                            paused: page.paused,
                            visible: !suppressed,
                            layout: l.clone(),
                            quality: q,
                            last_bounds: bounds,
                            surface,
                            has_frame: false,
                            decode_tx: Some(decode_tx),
                            decode_rx,
                            handle,
                        },
                        page: page.clone(),
                        properties: props,
                        frames: 0,
                        observed: serde_json::Value::Null,
                        problem: None,
                        #[cfg(debug_assertions)]
                        last_png: vec![],
                        #[cfg(debug_assertions)]
                        frame_size: (0, 0),
                    });
                }
                Err(e) => {
                    state.failed = Some(page.id.clone());
                    error = Some(format!("无法显示壁纸：{e}"));
                    clear = true;
                }
            }
        }
        if let Some(active) = &mut state.active {
            let mut dirty = false;
            let web = &mut active.web;
            if web.layout != l || web.quality != q {
                dirty = true;
                web.layout = l.clone();
                web.quality = q;
                web.surface.set_wallpaper_layout(presentation(&page));
                web.handle.send(WallpaperWebViewCommand::SetLayout {
                    layout: l,
                    kind_scene: scene,
                });
                web.handle.send(WallpaperWebViewCommand::SetBounds {
                    width: rw,
                    height: rh,
                    child_bounds: bounds,
                });
            }
            if web.last_bounds != bounds {
                dirty = true;
                web.last_bounds = bounds;
                web.handle.send(WallpaperWebViewCommand::SetBounds {
                    width: rw,
                    height: rh,
                    child_bounds: bounds,
                });
            }
            if web.paused != page.paused {
                web.paused = page.paused;
                web.handle
                    .send(WallpaperWebViewCommand::SetPaused(page.paused));
            }
            if web.interactive != interactive {
                web.interactive = interactive;
                web.handle.send(WallpaperWebViewCommand::SetInteractive {
                    interactive,
                    parent_hwnd: parent,
                    bounds,
                });
            }
            if web.visible == suppressed {
                web.visible = !suppressed;
                web.handle
                    .send(WallpaperWebViewCommand::SetVisible(!suppressed));
            }
            let props = page.properties();
            if props != active.properties {
                active.properties = props.clone();
                web.handle
                    .send(WallpaperWebViewCommand::SetProperties(props));
            }
            active.page = page;
            let mut png = None;
            while let Some(event) = web.handle.try_recv() {
                match event {
                    WallpaperWebViewEvent::FramePng { png_bytes, .. } => png = Some(png_bytes),
                    WallpaperWebViewEvent::Error(e) => {
                        active.problem = Some(e.clone());
                        error = Some(e);
                    }
                    WallpaperWebViewEvent::Observed(v) => active.observed = v,
                    WallpaperWebViewEvent::ExitInteraction => exit = active.page.interactive,
                    WallpaperWebViewEvent::Ready | WallpaperWebViewEvent::Closed => {}
                }
            }
            if let Some(bytes) = png {
                #[cfg(debug_assertions)]
                {
                    active.last_png = bytes.clone();
                }
                if let Some(tx) = &web.decode_tx {
                    let _ = tx.try_send(bytes);
                }
            }
            if let Some((w, h, pixels, is_bgra)) = web.latest_pixels() {
                #[cfg(debug_assertions)]
                { active.frame_size = (w, h); }
                web.surface
                    .set_picture(Some(MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                        width: w,
                        height: h,
                        pixels,
                        is_bgra,
                        opacity: 1.,
                        uv_origin: [0., 0.],
                        uv_size: [1., 1.],
                    })));
                dirty = true;
                web.has_frame = true;
                active.frames += 1;
            }
            if web.has_frame && !suppressed && !interactive {
                if dirty
                    || app
                        .shell
                        .read(cx)
                        .wallpaper_video
                        .as_ref()
                        .is_none_or(|s| !Arc::ptr_eq(s, &web.surface))
                {
                    surface = Some(web.surface.clone());
                }
                clear = false;
            } else if suppressed || interactive {
                clear = true;
            }
        }
        let want = playing && !suppressed && state.active.as_ref().is_some_and(|a| a.web.has_frame);
        app.playing_music.update(cx, |pm, cx| {
            let State {
                previous_ink,
                applied_ink,
                ..
            } = &mut *state;
            if reconcile_playing_ink(
                &mut pm.stage.page_background_ink,
                previous_ink,
                applied_ink,
                want,
            ) {
                cx.notify()
            }
        });
    });
    if clear {
        app.shell.update(cx, |s, cx| {
            if s.wallpaper_video.take().is_some() {
                cx.notify()
            }
        });
    } else if let Some(surface) = surface {
        app.shell.update(cx, |s, cx| {
            s.wallpaper_video = Some(surface);
            cx.notify()
        });
    }
    if let Some(error) = error {
        if let Ok(mut g) = app.shared.lock() {
            g.plugins.error = Some(error.clone());
            for f in &mut g.settings_workspace.plugin_forms {
                if f.is_wallpaper_picker() {
                    f.feedback = error.clone();
                }
            }
        }
        cx.notify();
    }
    if exit {
        if let Some(rt) = app.runtime.clone() {
            gpui_tokio::Tokio::spawn(cx, async move {
                let _ = rt
                    .invoke_plugin_command(ID, "we.appearance.interact", &[])
                    .await;
            })
            .detach();
        }
    }
    handled
}
