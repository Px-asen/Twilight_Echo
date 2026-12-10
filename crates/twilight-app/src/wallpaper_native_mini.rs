//! The mini player owns a browser viewport, so responsive wallpapers lay out at its actual size.
use super::*;
#[derive(Default)]
struct Mini {
    active: Option<Active>,
    failed: Option<String>,
}
thread_local! {static MINI:RefCell<Mini>=RefCell::new(Mini::default());}

pub(super) fn surface() -> Option<Arc<MvVideoSurface>> {
    MINI.with(|c| {
        c.borrow()
            .active
            .as_ref()
            .filter(|a| a.web.has_frame)
            .map(|a| a.web.surface.clone())
    })
}
#[cfg(debug_assertions)]
pub(super) fn probe_snapshot() -> serde_json::Value {
    MINI.with(|c|{let s=c.borrow();let Some(a)=&s.active else{return serde_json::Value::Null};a.web.handle.send(WallpaperWebViewCommand::Inspect);serde_json::json!({"id":a.page.id,"frames":a.frames,"frameSize":a.frame_size,"paused":a.web.paused,"observed":a.observed,"error":a.problem})})
}
#[cfg(debug_assertions)]
pub(super) fn probe_close() {
    MINI.with(|c| *c.borrow_mut() = Mini::default());
}
pub(super) fn tick(
    app: &mut TwilightDesktopApp,
    cx: &mut Context<TwilightDesktopApp>,
    page: Option<&Page>,
) {
    let page = page.filter(|p| p.layout.mini_cover);
    let viewport = app.mini_player_win.and_then(|h| {
        h.update(cx, |_, w, _| {
            let size = w.viewport_size();
            (
                size.width.as_f32().round().max(1.) as i32,
                size.height.as_f32().round().max(1.) as i32,
            )
        })
        .ok()
    });
    MINI.with(|cell| {
        let mut state = cell.borrow_mut();
        let Some((page, (width, height))) = page.zip(viewport) else {
            state.active = None;
            state.failed = None;
            return;
        };
        let mut page = page.clone();
        page.interactive = false;
        if page.layout.quality == "original" {
            page.layout.quality = "720".into();
        }
        let scene = page.kind == "scene";
        let q = quality(&page);
        let l = layout(&page);
        let (rw, rh) = if scene {
            wallpaper_scene_raster_size(q)
        } else {
            (width, height)
        };
        let bounds = (0, 0, width, height);
        if state
            .active
            .as_ref()
            .is_some_and(|a| !Arc::ptr_eq(&a.page.resources, &page.resources))
        {
            state.active = None;
            state.failed = None;
        }
        if state.active.is_none() && state.failed.as_deref() != Some(page.id.as_str()) {
            let resource = page.resources.clone();
            let properties = page.properties();
            let spec = WallpaperWebViewSpec {
                url: page.url(),
                policy: WallpaperSandboxPolicy {
                    allowed_origin: ORIGIN.into(),
                    interactive: false,
                    muted: true,
                    kind_scene: scene,
                },
                layout: l.clone(),
                width: rw,
                height: rh,
                capture_interval_ms: 34,
                parent_hwnd: None,
                child_bounds: bounds,
                properties: properties.clone(),
                resources: Some(Arc::new(move |url, method, range| {
                    resource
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
                        page: page.clone(),
                        properties,
                        frames: 0,
                        observed: serde_json::Value::Null,
                        problem: None,
                        #[cfg(debug_assertions)]
                        last_png: Vec::new(),
                        #[cfg(debug_assertions)]
                        frame_size: (0, 0),
                        web: ActiveWebWallpaper {
                            id: page.id.clone(),
                            url: page.url(),
                            kind_scene: scene,
                            interactive: false,
                            paused: page.paused,
                            visible: true,
                            layout: l.clone(),
                            quality: q,
                            last_bounds: bounds,
                            surface,
                            has_frame: false,
                            decode_tx: Some(decode_tx),
                            decode_rx,
                            handle,
                        },
                    });
                }
                Err(e) => {
                    state.failed = Some(page.id.clone());
                    if let Ok(mut g) = app.shared.lock() {
                        g.plugins.error = Some(format!("迷你播放器壁纸无法显示：{e}"));
                    }
                }
            }
        }
        let Some(active) = &mut state.active else {
            return;
        };
        let web = &mut active.web;
        if web.layout != l || web.quality != q {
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
                WallpaperWebViewEvent::Observed(v) => active.observed = v,
                WallpaperWebViewEvent::Error(e) => active.problem = Some(e),
                WallpaperWebViewEvent::Ready
                | WallpaperWebViewEvent::Closed
                | WallpaperWebViewEvent::ExitInteraction => {}
            }
        }
        if let Some(bytes) = png {
            if let Some(tx) = &web.decode_tx {
                let _ = tx.try_send(bytes);
            }
        }
        let mut rgba = None;
        while let Ok(pixels) = web.decode_rx.try_recv() {
            rgba = Some(pixels)
        }
        if let Some((w, h, pixels)) = rgba {
            #[cfg(debug_assertions)]
            { active.frame_size = (w, h); }
            web.surface
                .set_picture(Some(MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                    width: w,
                    height: h,
                    pixels,
                    is_bgra: false,
                    opacity: 1.,
                    uv_origin: [0., 0.],
                    uv_size: [1., 1.],
                })));
            web.has_frame = true;
            active.frames += 1;
        }
    });
}
