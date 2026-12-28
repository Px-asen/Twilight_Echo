//! Native shell capture and its interactive GPU viewport. No runtime or provider is mounted here.
use super::*;
#[path = "camera_rulers.rs"]
mod camera_rulers;
#[path = "workshop_canvas_edit.rs"]
mod canvas_edit;
#[path = "native_player.rs"]
mod native_player;
#[cfg(windows)]
#[path = "preview_window.rs"]
mod preview_window;
#[path = "workshop_settings_preview.rs"]
mod settings_preview;
#[path = "workshop_canvas.rs"]
mod workshop_canvas;
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use twilight_gpu_fx::appearance_preview::{
    PreviewCamera, PreviewGpuCache, PreviewPlane, PreviewSurface,
};
use twilight_shell::{ShellPreviewLayer, metrics::ShellRect};
use twilight_ui::workspaces::appearance_workspace::AppearanceWorkspaceActions;

#[derive(Clone, PartialEq)]
struct SceneKey {
    locale: twilight_core::AppLocale,
    draft: AppearanceSnapshot,
    reduced_motion: bool,
    viewport: [u32; 2],
    navigation: bool,
    player: bool,
    workshop_surface: Option<WorkshopSurface>,
    workshop_state: WorkshopPreviewState,
    workshop_width: u16,
    inner_only: bool,
    drag_layer: Option<WorkshopLayer>,
    bar: bar_preferences::EditorValue,
}

impl SceneKey {
    fn source_size(&self) -> (f32, f32) {
        if self.workshop_surface.is_some() {
            (self.workshop_width as f32, 760.)
        } else {
            (self.viewport[0] as f32, self.viewport[1] as f32)
        }
    }
}

#[derive(Clone, Copy)]
struct Region {
    part: AppearancePartId,
    bounds: ShellRect,
    depth: f32,
}

struct NativePreview {
    hidden: Option<WindowHandle<AppShellView>>,
    key: Option<SceneKey>,
    full: Arc<[PreviewPlane]>,
    layers: Arc<[PreviewPlane]>,
    regions: Vec<Region>,
    player_regions: HashMap<&'static str, ShellRect>,
    workshop_hosts: HashMap<WorkshopSurface, (ShellRect, [f32; 2])>,
    revision: u64,
    generation: u64,
    error: Option<String>,
    cache: PreviewGpuCache,
    current: PreviewCamera,
    from: PreviewCamera,
    target: PreviewCamera,
    changed_at: Instant,
    stage: Rc<RefCell<Bounds<Pixels>>>,
    stage_hit: Rc<std::cell::Cell<Option<HitboxId>>>,
    drag: Option<Point<Pixels>>,
    pan_distance: f32,
    ruler_drag: Option<camera_rulers::Axis>,
    hover_tilt: [f32; 2],
    ruler_focus: [FocusHandle; 4],
    camera_focus: FocusHandle,
    layer_drag: Option<canvas_edit::Drag>,
    flat_wheel_center: [f32; 2],
    editor_focus: FocusHandle,
    settings_controls: Entity<settings_preview::Controls>,
    settings_check: Option<[f32; 4]>,
    settings_button: Option<[f32; 4]>,
    source_draws: u64,
    source_viewport: [f32; 4],
    pending_decorations: twilight_ui::workshop_decoration::PendingDecorations,
    pending_skins: twilight_ui::appearance_skin::PendingSkins,
    captured_workshop: Option<(WorkshopSurface, WorkshopPreviewState)>,
    captured_generation: u64,
    captured_player_mode: Option<&'static str>,
}

impl NativePreview {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |s, w, _| {
            if !w.is_window_active()
                && (s.layer_drag.take().is_some()
                    | s.ruler_drag.take().is_some()
                    | s.drag.take().is_some())
            {
                w.release_pointer();
                w.refresh();
            }
        })
        .detach();
        cx.on_release(|state, cx| {
            if let Some(hidden) = state.hidden.take() {
                ActiveThemeState::remove_window_theme(hidden.window_id(), cx);
                let _ = hidden.update(cx, |_, w, _| w.remove_window());
            }
        })
        .detach();
        let camera = PreviewCamera {
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
            spacing: 0.,
            center: [0., 0.],
        };
        Self {
            hidden: None,
            key: None,
            full: Arc::from([]),
            layers: Arc::from([]),
            regions: vec![],
            player_regions: HashMap::new(),
            workshop_hosts: HashMap::new(),
            revision: 0,
            generation: 0,
            error: None,
            cache: Default::default(),
            current: camera,
            from: camera,
            target: camera,
            changed_at: Instant::now(),
            stage: Rc::new(RefCell::new(Bounds::default())),
            stage_hit: Default::default(),
            drag: None,
            pan_distance: 0.,
            ruler_drag: None,
            hover_tilt: [0., 0.],
            ruler_focus: std::array::from_fn(|_| cx.focus_handle()),
            camera_focus: cx.focus_handle(),
            layer_drag: None,
            flat_wheel_center: [0., 0.],
            editor_focus: cx.focus_handle(),
            settings_controls: cx.new(|_| Default::default()),
            settings_check: None,
            settings_button: None,
            source_draws: 0,
            source_viewport: [0.; 4],
            pending_decorations: Default::default(),
            pending_skins: Default::default(),
            captured_workshop: None,
            captured_generation: 0,
            captured_player_mode: None,
        }
    }

    fn request(&mut self, key: SceneKey, theme: ActiveThemeState, cx: &mut Context<Self>) {
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let (source_width, source_height) = key.source_size();
        if key.workshop_surface == Some(WorkshopSurface::Settings)
            && self.key.as_ref().is_none_or(|previous| {
                previous.workshop_surface != key.workshop_surface
                    || previous.draft.workshop_project.id != key.draft.workshop_project.id
            })
        {
            self.settings_controls = cx.new(|_| Default::default());
            self.settings_check = None;
            self.settings_button = None;
        }
        self.key = Some(key.clone());
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let prepared = this.update(cx, |state, cx| state.prepare_window(&key, &theme, cx));
            let resize = match prepared {
                Ok(Ok(resize)) => resize,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |state, cx| {
                        state.error = Some(format!("预览窗口无法初始化：{error}"));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            #[cfg(windows)]
            if let Some((handle, scale)) = resize {
                // SetWindowPos must run off the UI thread, since WM_SIZE synchronously
                // returns into GPUI. Explicit no-activate flags preserve the user's window.
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        preview_window::resize_hidden_client(
                            handle,
                            (source_width * scale).round() as i32,
                            (source_height * scale).round() as i32,
                        )
                    })
                    .await;
                if let Err(error) = result {
                    let _ = this.update(cx, |state, cx| {
                        state.error = Some(format!("预览窗口尺寸无法更新：{error}"));
                        cx.notify();
                    });
                    return;
                }
            }
            // Asset completion redraws the hidden source, but cached preview planes
            // need their own recapture. Camera frames keep using the existing cache.
            for pass in 0..2 {
                cx.background_executor()
                    .timer(Duration::from_millis(if pass == 0 { 1 } else { 80 }))
                    .await;
                let Ok(continue_capture) = this.update(cx, |state, cx| {
                    if state.generation != generation {
                        return false;
                    }
                    if let Err(error) = state.capture(&key, &theme, cx) {
                        #[cfg(feature = "visual-tests")]
                        eprintln!("appearance preview: capture failed: {error}");
                        state.error = Some(format!("预览未能更新：{error}"));
                    }
                    cx.notify();
                    true
                }) else {
                    return;
                };
                if !continue_capture {
                    return;
                }
                if pass == 0 {
                    loop {
                        let ready = this.update(cx, |s, cx| {
                            (s.generation == generation,
                                s.pending_decorations.ready(cx) && s.pending_skins.ready(cx))
                        });
                        match ready {
                            Ok((true, true)) => break,
                            Ok((true, false)) => {
                                cx.background_executor()
                                    .timer(Duration::from_millis(30))
                                    .await
                            }
                            _ => return,
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn prepare_window(
        &mut self,
        key: &SceneKey,
        theme: &ActiveThemeState,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<(usize, f32)>> {
        let (source_width, source_height) = key.source_size();
        let model = scene_model(key, theme);
        let hidden = if let Some(h) = self.hidden {
            h
        } else {
            let options = WindowOptions {
                show: false,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(source_width), px(source_height)),
                ))),
                ..Default::default()
            };
            let h = cx.open_window_sync(options, |_, cx| {
                cx.new(|_| {
                    AppShellView::with_model(
                        &CoreRuntimeInfo::default(),
                        model.clone(),
                        Default::default(),
                    )
                })
            })?;
            #[cfg(feature = "visual-tests")]
            eprintln!("appearance preview: hidden window opened");
            self.hidden = Some(h);
            h
        };
        hidden.update(cx, |_, window, _| {
            let size = window.viewport_size();
            let scale = window.scale_factor();
            self.source_viewport = [size.width.as_f32(), size.height.as_f32(), scale, 0.];
            #[cfg(feature = "visual-tests")]
            eprintln!(
                "appearance preview: initial source viewport {:?}",
                self.source_viewport
            );
            if (size.width.as_f32() - source_width).abs() < 1.
                && (size.height.as_f32() - source_height).abs() < 1.
            {
                return Ok(None);
            }
            #[cfg(windows)]
            {
                let hwnd = crate::capture::extract_window_hwnd(window)
                    .ok_or_else(|| anyhow::anyhow!("预览渲染窗口句柄不可用"))?;
                Ok(Some((hwnd.0 as usize, scale)))
            }
            #[cfg(unix)]
            {
                window.resize(gpui::size(gpui::px(source_width), gpui::px(source_height)));
                Ok(None)
            }
        })?
    }

    fn capture(
        &mut self,
        key: &SceneKey,
        theme: &ActiveThemeState,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let (source_width, source_height) = key.source_size();
        let model = scene_model(key, theme);
        let hidden = self
            .hidden
            .ok_or_else(|| anyhow::anyhow!("预览渲染窗口尚未就绪"))?;
        ActiveThemeState::set_window_theme(hidden.window_id(), theme.clone(), cx);
        let theme_copy = theme.clone();
        let player = key.player;
        let workshop_local = key
            .workshop_surface
            .filter(|s| {
                matches!(
                    s,
                    WorkshopSurface::App
                        | WorkshopSurface::LocalHome
                        | WorkshopSurface::LocalLibrary
                )
            })
            .map(|s| cx.new(|_| {
                let page=workshop_canvas::local_page(s, key.workshop_state, theme, model.window.width);
                #[cfg(feature="visual-tests")]
                if s==WorkshopSurface::LocalLibrary && std::env::var_os("TWILIGHT_GPUI_STUDIO_LIBRARY_CSS").is_some() {
                    if let Ok(offset)=std::env::var("TWILIGHT_GPUI_LIBRARY_PREVIEW_SCROLL").unwrap_or_default().parse::<f32>() {
                        page.table_scroll.0.borrow().base_handle.set_offset(point(px(0.),px(-offset)));
                    }
                }
                page
            }));
        let page_kind = match key.workshop_surface {
            Some(WorkshopSurface::StreamingHome | WorkshopSurface::StreamingLibrary) => AppBackgroundPage::Streaming,
            Some(WorkshopSurface::Settings) => AppBackgroundPage::Settings,
            _ if player => AppBackgroundPage::Player,
            _ => AppBackgroundPage::Local,
        };
        let background = theme.resolved_page_background(Some(page_kind));
        let background_image = background
            .has_image
            .then(|| theme.native_asset_url(&background.background.image))
            .flatten();
        let background_color = background.color_override.then(|| {
            if theme.tone == ThemeTone::Dark {
                background.background.dark.clone()
            } else {
                background.background.light.clone()
            }
        });
        // Workshop's iframe paints --te-local-bg on its local scene, independently
        // of --te-app-bg on the trial window and --te-settings-bg on the editor.
        let background_color = background_color.or_else(|| {
            if key.workshop_surface == Some(WorkshopSurface::LocalLibrary)
                && theme.tone == ThemeTone::PureWhite && !background.custom_background {
                return Some("#ffffff".into());
            }
            (!background.custom_background
                && matches!(
                    key.workshop_surface,
                    Some(
                        WorkshopSurface::App
                            | WorkshopSurface::LocalHome
                            | WorkshopSurface::LocalLibrary
                    )
                ))
            .then(|| theme.runtime.tokens.get("surface.local").cloned())
            .flatten()
        });
        let background_bitmap = background_image.as_deref().and_then(|source| {
            let bytes = twilight_ui::decode_data_uri_asset(source)
                .map(|(_, bytes)| bytes)
                .or_else(|| std::fs::read(source).ok())?;
            let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
            Some(WallpaperImageBitmap {
                cache_key: source.into(),
                width: rgba.width(),
                height: rgba.height(),
                rgba_pixels: Arc::from(rgba.into_raw()),
            })
        });
        let settings = (key.workshop_surface == Some(WorkshopSurface::Settings))
            .then(|| self.settings_controls.clone());
        let workshop_surface = key.workshop_surface;
        let workshop_state = key.workshop_state;
        let geometry = hidden.update(cx, move |view, _, cx| {
            view.model = model;
            view.theme_override = Some(theme_copy.clone());
            view.default_home_ambient_allowed = matches!(workshop_surface, Some(WorkshopSurface::App | WorkshopSurface::LocalHome));
            view.background_color = background_color;
            view.background_image = background_image;
            view.background_bitmap = background_bitmap;
            view.background_effect = background.effect;
            view.set_content_renderer(Arc::new(move |_, geom| {
                PreviewContent {
                    theme: theme_copy.clone(),
                    // The shell retains the full background box and pushes only
                    // its page contents with padding when navigation is open.
                    width: if workshop_local.is_some() && geom.custom_grid.is_none() {
                        (geom.content_rect.width - geom.frame.content_left_padding).max(1.)
                    } else {
                        geom.content_rect.width
                    },
                    player,
                    workshop_local: workshop_local.clone(),
                    controls: settings.clone(),
                    workshop_surface,
                    workshop_state,
                }
                .into_any_element()
            }));
            cx.notify();
            view.resolve_geometry_with_theme(view.theme_override.as_ref())
        })?;
        let audit_before = cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .map(|a| a.elements.clone());
        if audit_before.is_none() {
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        }
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
            audit.elements.retain(|name, _| !name.starts_with("workshop-decoration-"));
        });
        let mut captured_regions = HashMap::<String, [f32; 4]>::new();
        twilight_ui::workshop_decoration::begin_capture(hidden.window_id(), cx);
        twilight_ui::appearance_skin::begin_capture(hidden.window_id(), cx);
        let capture_result = (|| -> anyhow::Result<(Vec<PreviewPlane>, Vec<PreviewPlane>)> {
            let mut full = vec![];
            let mut layers = vec![];
            let mut backdrop: Option<image::RgbaImage> = None;
            for (layer, depth) in [
                (
                    if key.inner_only {
                        ShellPreviewLayer::ContentBackground
                    } else {
                        ShellPreviewLayer::All
                    },
                    0.,
                ),
                (ShellPreviewLayer::AllWithoutPlayer, 0.),
                (ShellPreviewLayer::Outer, 0.),
                (ShellPreviewLayer::ContentBackground, 1.),
                (ShellPreviewLayer::ContentForeground, 2.),
                (ShellPreviewLayer::Navigation, 5.),
                (ShellPreviewLayer::Player, 4.),
                (ShellPreviewLayer::Title, 5.),
            ] {
                if key.inner_only && layer == ShellPreviewLayer::ContentForeground {
                    continue;
                }
                hidden.update(cx, |view, _, cx| {
                    view.preview_layer = Some(layer);
                    cx.notify();
                })?;
                let image = cx.update_window(hidden.into(), |_, window, cx| {
                    let size = window.viewport_size();
                    self.source_viewport = [
                        size.width.as_f32(),
                        size.height.as_f32(),
                        window.scale_factor(),
                        0.,
                    ];
                    anyhow::ensure!(
                        (size.width.as_f32() - source_width).abs() < 1.
                            && (size.height.as_f32() - source_height).abs() < 1.,
                        "native preview source viewport differs: {:?}",
                        self.source_viewport
                    );
                    window.draw(cx).clear(cx);
                    #[cfg(feature = "visual-tests")]
                    if layer == ShellPreviewLayer::All
                        && key.workshop_surface == Some(WorkshopSurface::LocalHome)
                        && std::env::var_os("TWILIGHT_GPUI_HOME_SHELVES_CSS").is_some()
                        && let Ok(target) = std::env::var("TWILIGHT_GPUI_HOME_SHELVES_PREVIEW_TARGET")
                    {
                        // The original fixture scrolls the real iframe before taking
                        // the editor image. Exercise that same source scroll here,
                        // before the existing GPU preview capture publishes its planes.
                        for _ in 0..4 {
                            let bounds = cx.global::<twilight_ui::audit::NativeUiAudit>()
                                .elements.get(&target).and_then(|values| values.first()).copied()
                                .ok_or_else(|| anyhow::anyhow!("missing Workshop shelf framing {target}"))?;
                            let delta = 80. - bounds[1];
                            if delta.abs() < 0.75 { break; }
                            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                                position: point(size.width / 2., px(350.)),
                                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                                ..Default::default()
                            }), cx);
                            window.refresh();
                            window.draw(cx).clear(cx);
                        }
                        let bounds = cx.global::<twilight_ui::audit::NativeUiAudit>()
                            .elements.get(&target).and_then(|values| values.first()).copied();
                        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                            "home-css-preview-shelves".into(),
                            serde_json::json!({"target":target,"bounds":bounds,"viewport":[size.width.as_f32(),size.height.as_f32()]}).to_string(),
                        );
                    }
                    if layer == ShellPreviewLayer::All {
                        if cx.try_global::<twilight_ui::native_style_scope::NativeStyleAudit>().is_some() {
                            let home_bounds=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter()
                                .filter(|(name,_)|name.starts_with("appearance-local-home-")||name.as_str()=="home-hero-shuffle-bounds")
                                .map(|(name,bounds)|(name.clone(),bounds.clone())).collect::<std::collections::BTreeMap<_,_>>();
                            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("home-css-preview-geometry".into(),serde_json::json!({"viewport":[size.width.as_f32(),size.height.as_f32()],"marks":home_bounds}).to_string());
                        }
                        for name in [
                            "workshop-demo-check",
                            "workshop-demo-ordinary",
                            "appearance-home-card",
                            "appearance-local-home-card",
                            "appearance-local-home-play",
                            "od-hero-play",
                            "appearance-player-cover",
                            "appearance-player-lyrics",
                        ] {
                            if let Some(bounds) = cx
                                .global::<twilight_ui::audit::NativeUiAudit>()
                                .elements
                                .get(name)
                                .and_then(|v| v.first())
                            {
                                captured_regions.insert(name.into(), *bounds);
                            }
                        }
                        for surface in twilight_theme::WORKSHOP_SURFACES {
                            for prefix in ["workshop-decoration-host-", "workshop-decoration-owner-"] {
                                let name = format!("{prefix}{}", surface.as_str());
                                if let Some(bounds) = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(&name).and_then(|v| v.first()) {
                                    captured_regions.insert(name, *bounds);
                                }
                            }
                        }
                    }
                    window.render_to_image()
                })??;
                let image = if image.width() != source_width as u32
                    || image.height() != source_height as u32
                {
                    image::imageops::resize(
                        &image,
                        source_width as u32,
                        source_height as u32,
                        image::imageops::FilterType::Lanczos3,
                    )
                } else {
                    image
                };
                let mut image = image;
                if layer == ShellPreviewLayer::AllWithoutPlayer {
                    backdrop = Some(image);
                    continue;
                }
                if layer == ShellPreviewLayer::Player
                    && !key.inner_only
                    && let (Some(all), Some(behind)) = (full.first(), backdrop.as_ref())
                {
                    // Backdrop blur/glass needs the real scene. Recover the premultiplied
                    // material from the composited scene, underlying scene and isolated alpha.
                    let all: &PreviewPlane = all;
                    for ((out, over), under) in image
                        .as_mut()
                        .chunks_exact_mut(4)
                        .zip(all.pixels.chunks_exact(4))
                        .zip(behind.as_raw().chunks_exact(4))
                    {
                        let a = out[3] as u16;
                        if a == 0 {
                            continue;
                        }
                        for c in 0..3 {
                            out[c] = (over[c] as u16)
                                .saturating_sub((under[c] as u16 * (255 - a) + 127) / 255)
                                .min(a) as u8;
                        }
                    }
                }
                self.source_draws += 1;
                let plane = PreviewPlane {
                    width: image.width(),
                    height: image.height(),
                    pixels: Arc::from(image.into_raw()),
                    depth,
                    opacity: 1.,
                };
                if full.is_empty() {
                    full.push(plane);
                    // A live gesture is only available in the flat editor. Rebuilding
                    // the five exploded planes for each pointer move adds no visible result.
                    if key.drag_layer.is_some() {
                        break;
                    }
                } else {
                    layers.push(plane);
                }
            }
            Ok((full, layers))
        })();
        if let Some(elements) = audit_before {
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                audit.elements = elements
            });
        } else {
            cx.remove_global::<twilight_ui::audit::NativeUiAudit>();
        }
        self.pending_decorations = twilight_ui::workshop_decoration::end_capture(cx);
        self.pending_skins = twilight_ui::appearance_skin::end_capture(cx);
        let (full, layers) = capture_result?;
        // Retain the previous complete scene until its requested decorations and
        // skins are ready, then capture the real source again for this generation.
        if !self.pending_decorations.is_empty() || !self.pending_skins.is_empty() {
            return Ok(());
        }

        self.full = Arc::from(full);
        if !layers.is_empty() {
            self.layers = Arc::from(layers);
        }
        self.revision = self.revision.wrapping_add(1);
        self.captured_workshop = key.workshop_surface.map(|surface| (surface, key.workshop_state));
        self.captured_generation = self.generation;
        self.captured_player_mode = Some(match geometry.player_bar.presentation.mode {
            twilight_shell::player_bar::PlayerBarMode::Standard => "standard",
            twilight_shell::player_bar::PlayerBarMode::Mini => "mini",
            twilight_shell::player_bar::PlayerBarMode::Compact => "compact",
        });
        self.error = None;
        self.settings_check = captured_regions.get("workshop-demo-check").copied();
        self.settings_button = captured_regions.get("workshop-demo-ordinary").copied();
        let content = geometry.content_rect;
        let region = |name: &str, fallback: ShellRect| {
            captured_regions
                .get(name)
                .map_or(fallback, |[x, y, width, height]| ShellRect {
                    x: *x,
                    y: *y,
                    width: *width,
                    height: *height,
                })
        };
        self.player_regions.clear();
        self.workshop_hosts.clear();
        for surface in twilight_theme::WORKSHOP_SURFACES {
            let name = format!("workshop-decoration-host-{}", surface.as_str());
            let owner = format!("workshop-decoration-owner-{}", surface.as_str());
            if let (Some(_), Some([_, _, width, height])) = (captured_regions.get(&name), captured_regions.get(&owner)) {
                self.workshop_hosts.insert(*surface, (region(&name, content), [*width, *height]));
            }
        }
        if key.player {
            for (target, name) in [
                ("cover", "appearance-player-cover"),
                ("lyrics", "appearance-player-lyrics"),
            ] {
                if captured_regions.contains_key(name) {
                    self.player_regions.insert(target, region(name, content));
                }
            }
        }
        self.regions = vec![
            Region {
                part: AppearancePartId::OuterPanel,
                bounds: ShellRect {
                    x: 0.,
                    y: 0.,
                    width: source_width,
                    height: source_height,
                },
                depth: 0.,
            },
            Region {
                part: AppearancePartId::InnerPanel,
                bounds: content,
                depth: 2.,
            },
            Region {
                part: AppearancePartId::Card,
                bounds: region(
                    if captured_regions.contains_key("appearance-local-home-card") {"appearance-local-home-card"} else {"appearance-home-card"},
                    ShellRect {
                        x: content.x + 48.,
                        y: content.y + 136.,
                        width: (content.width - 96.).max(100.),
                        height: 310.,
                    },
                ),
                depth: 2.,
            },
            Region {
                part: AppearancePartId::Controls,
                bounds: region(
                    if captured_regions.contains_key("appearance-local-home-play") {"appearance-local-home-play"} else {"od-hero-play"},
                    ShellRect {
                        x: content.x + 92.,
                        y: content.y + 342.,
                        width: 150.,
                        height: 46.,
                    },
                ),
                depth: 2.,
            },
            Region {
                part: AppearancePartId::Material,
                bounds: ShellRect {
                    x: 0.,
                    y: 0.,
                    width: source_width,
                    height: 40.,
                },
                depth: 5.,
            },
            Region {
                part: AppearancePartId::PlayerBar,
                bounds: geometry.player_bar.bounds,
                depth: 4.,
            },
        ];
        if key.player {
            self.regions.retain(|region| {
                !matches!(
                    region.part,
                    AppearancePartId::InnerPanel
                        | AppearancePartId::Card
                        | AppearancePartId::Controls
                )
            });
            self.regions.push(Region {
                part: AppearancePartId::PlayerPage,
                bounds: content,
                depth: 2.,
            });
        }
        if key.navigation {
            self.regions.push(Region {
                part: AppearancePartId::Navigation,
                bounds: geometry.side_menu.bounds,
                depth: 5.,
            });
        }
        Ok(())
    }

    fn camera(&mut self, target: PreviewCamera) -> (PreviewCamera, bool) {
        let now = Instant::now();
        if self.target != target {
            self.from = self.current;
            self.target = target;
            self.changed_at = now;
        }
        let t = (now.duration_since(self.changed_at).as_secs_f32() / 0.22).clamp(0., 1.);
        let t = 1. - (1. - t).powi(3);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        self.current = PreviewCamera {
            yaw: lerp(self.from.yaw, target.yaw),
            pitch: lerp(self.from.pitch, target.pitch),
            zoom: lerp(self.from.zoom, target.zoom),
            spacing: lerp(self.from.spacing, target.spacing),
            center: [
                lerp(self.from.center[0], target.center[0]),
                lerp(self.from.center[1], target.center[1]),
            ],
        };
        (self.current, t < 1.)
    }
}

fn scene_model(key: &SceneKey, theme: &ActiveThemeState) -> ShellViewModel {
    let (source_width, source_height) = key.source_size();
    let mut model = ShellViewModel::default();
    model.window.width = source_width;
    model.window.height = source_height;
    model.window.has_player_bar = true;
    model.window.scroll_behind_caption = matches!(key.workshop_surface, Some(WorkshopSurface::LocalLibrary | WorkshopSurface::StreamingHome | WorkshopSurface::StreamingLibrary));
    model.menu_open = key.navigation;
    model.appearance_reference_preview = key.workshop_surface.is_some();
    model.titlebar_preview = true;
    model.active_page_id = match key.workshop_surface {
        Some(WorkshopSurface::LocalLibrary) => "workshop-preview-library",
        Some(WorkshopSurface::Settings) => "workshop-preview-settings",
        Some(WorkshopSurface::StreamingHome) => "streaming-home",
        Some(WorkshopSurface::StreamingLibrary) => "library",
        Some(WorkshopSurface::Player) => "workshop-preview-player",
        _ => "local-home",
    }
    .into();
    model.locale = key.locale;
    model.active_route_title = twilight_core::pick(key.locale, "主页", "Home").into();
    let navigation = key
        .draft
        .draft
        .navigation_pages
        .clone()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    model.pages = crate::navigation_projection::project_catalog(&navigation, &Default::default(), key.locale);
    model.expanded_groups.clear();
    model.theme_mode = if theme.tone == ThemeTone::Dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    model.preset_id = match theme.selection {
        ThemeSelection::Builtin { id } => id,
        _ => theme
            .user_profile
            .as_ref()
            .and_then(|p| p.source.as_ref())
            .map_or(BuiltInThemePresetId::TwilightEchoDefault, |s| s.preset_id),
    };
    let preset = twilight_shell::shell_grid::resolve_preset_shell_profile(model.preset_id);
    key.bar
        .apply_shell(&mut model, preset.default_player_bar_mode);
    model.player_bar_materials = Some(key.bar.materials.clone());
    model.player_bar_visibility = twilight_shell::player_bar::PlayerBarVisibility::Visible;
    model.liquid_glass_chrome = key.workshop_surface.is_none() && theme.liquid_glass.playbar_enabled;
    model.playback.track_id = Some("appearance-sample-0".into());
    model.playback.title = twilight_core::pick(key.locale, "夜空中的旋律", "Midnight Melody").into();
    model.playback.artist = twilight_core::pick(key.locale, "示例歌手", "Sample Artist").into();
    model.playback.duration_sec = 180.;
    model.playback.position_sec = 62.;
    let preview_state = if key.workshop_surface.is_some() {key.workshop_state} else {WorkshopPreviewState::Normal};
    model.active_surface_empty = preview_state == WorkshopPreviewState::Empty;
    model.active_surface_loading = preview_state == WorkshopPreviewState::Loading;
    model.active_surface_done = preview_state == WorkshopPreviewState::Done;
    model.playback.is_playing = preview_state == WorkshopPreviewState::Listening;
    if key.workshop_surface.is_some() {
        model.playback.track_id = Some("workshop-preview:0".into());
        model.playback.duration_sec = 180.;
        model.playback.position_sec = if model.active_surface_done { 180. } else { 180. * 0.35 };
        model.playback.is_buffering = model.active_surface_loading;
    }
    model.auto_hide_revealed = true;
    model.bar_motion_ms = 0;
    model.hifi.cover_color = Some(0x2563eb);
    model.hifi.use_cover_theme = true;
    model
}

#[derive(IntoElement)]
struct PreviewContent {
    theme: ActiveThemeState,
    width: f32,
    player: bool,
    workshop_local: Option<Entity<twilight_pages::local_pages::LocalPagesView>>,
    controls: Option<Entity<settings_preview::Controls>>,
    workshop_surface: Option<WorkshopSurface>,
    workshop_state: WorkshopPreviewState,
}
impl RenderOnce for PreviewContent {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(controls) = self.controls {
            return controls.into_any_element();
        }
        if let Some(page) = self.workshop_local {
            page.update(cx, |page, _| page.home_host_width = Some(self.width));
            return page.into_any_element();
        }
        if matches!(self.workshop_surface, Some(WorkshopSurface::StreamingHome | WorkshopSurface::StreamingLibrary)) {
            return workshop_canvas::streaming_page(self.workshop_surface.unwrap(), self.workshop_state, &self.theme, self.width);
        }
        if self.workshop_surface == Some(WorkshopSurface::Player) {
            let locale = twilight_ui::ActiveLocaleState::current(cx);
            return div().relative().top(px(40.)).size_full().px(px(24.)).child(div().text_size(px(21.)).font_weight(FontWeight::BOLD).child(twilight_ui::l(locale, "播放栏与歌曲信息", "Player bar and track info")))
                .child(twilight_ui::l(locale, "检查封面、标题、进度和播放按钮。画布不会操作真实播放。", "Preview artwork, titles, progress, and controls without affecting playback."))
                .into_any_element();
        }
        if !self.player {
            return twilight_pages::local_pages::AppearanceDashboard {
                theme: self.theme,
                width: self.width,
            }
            .into_any_element();
        }
        native_player::render(&self.theme, self.width, window, cx)
    }
}

pub(super) fn render(
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    bar: &bar_preferences::EditorValue,
    tools: Option<AnyElement>,
    bottom_clearance: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state("appearance-native-scene", cx, |w, cx| {
        NativePreview::new(w, cx)
    });
    let confirmed = ActiveThemeState::try_global(cx)
        .cloned()
        .unwrap_or_default();
    let mut theme = super::preview_theme::preview_theme(model, &confirmed);
    if model.active_tab == AppearanceWorkspaceTab::Workshop {
        // WorkshopPreviewScene passes its state through the PlayerBar component,
        // whose actual root does not inherit that attribute. Its native sample
        // follows the observed selector contract rather than the page's state.
        if let Some(runtime) = theme.workshop_runtime.as_mut() {
            for layers in [&mut runtime.pure_white_layers, &mut runtime.dark_layers] {
                if let Some(player) = layers.get_mut(&WorkshopSurface::Player) {
                    player.retain(|layer| workshop_canvas::surface_includes_condition(WorkshopSurface::Player, model.preview_state, layer.condition));
                }
            }
        }
    }
    let drag_layer = canvas_edit::apply_transient(&state, model, &mut theme, window, cx);
    let mut preview_draft = DomainState::capture_snapshot(model);
    if model.active_tab == AppearanceWorkspaceTab::Workshop
        && let Some(base) = &model.workshop.candidate
    {
        // Candidate changes affect the rendered source while the persisted project
        // deliberately retains its old base until adoption.
        preview_draft.workshop_project.base = base.clone();
    }
    let key = SceneKey {
        locale: match twilight_ui::ActiveLocaleState::current(cx) {
            twilight_ui::UiLocale::ZhCn => twilight_core::AppLocale::ZhCn,
            twilight_ui::UiLocale::EnUs => twilight_core::AppLocale::EnUs,
        },
        draft: preview_draft,
        reduced_motion: cx.try_global::<twilight_ui::native_style_scope::NativeMediaPreferences>()
            .is_some_and(|preferences| preferences.reduced_motion),
        viewport: [
            window.viewport_size().width.as_f32().max(1.).round() as u32,
            window.viewport_size().height.as_f32().max(1.).round() as u32,
        ],
        drag_layer,
        navigation: model.preview_navigation_expanded,
        player: model.active_tab != AppearanceWorkspaceTab::Workshop
            && (model.active_part == AppearancePartId::PlayerPage
                || model.preview_surface == ThemePreviewSurface::Player),
        inner_only: (model.active_tab != AppearanceWorkspaceTab::Workshop || model.workshop_part_focus)
            && model.active_part.canonical() == AppearancePartId::InnerPanel,
        workshop_width: model.workshop_width,
        workshop_surface: (model.active_tab == AppearanceWorkspaceTab::Workshop)
            .then_some(model.workshop.active_surface),
        workshop_state: model.preview_state,
        bar: bar.clone(),
    };
    let (source_width, source_height) = key.source_size();
    // The editor mask belongs to the source document. Its media conditions use
    // that document's viewport, not the outer editor or the unconditioned theme.
    let context_color = theme.workshop_runtime.as_ref().and_then(|runtime| {
        runtime.native_stylesheet.root_style_with_environment(
            theme.tone, &theme.runtime.css_variables, &theme.runtime.data_attributes,
            Some(twilight_theme::native_style::MediaEnvironment::viewport(source_width, source_height)
                .with_pointer(true, true)
                .with_preferences(key.reduced_motion, theme.palette.is_dark)),
        ).theme_tokens().get("surface.app").and_then(|value| twilight_ui::parse_css_color(value))
    }).unwrap_or_else(|| theme.tokens.color("surface.app"));
    let outer_radius = theme.runtime.css_variables.get("--te-window-outer-radius")
        .and_then(|v| twilight_ui::theme_cx::parse_css_length_px(v, source_width)).unwrap_or(10.);
    // Bootstrapping the second DX11 window can otherwise occupy the UI
    // thread between the first two frames of the Studio entrance.
    if state.read(cx).hidden.is_none()
        && twilight_ui::content_switch::entering(window, cx, "main-route-motion", "@appearance") {
        window.request_animation_frame();
    } else {
        state.update(cx, |s, cx| s.request(key, theme, cx));
    }
    let workshop = model.active_tab == AppearanceWorkspaceTab::Workshop;
    let width =
        (window.viewport_size().width.as_f32() - if workshop { (window.viewport_size().width.as_f32()*0.04).min(48.)*2. } else { 144. }).max(120.);
    let notice_height = if model.full_window_preview || twilight_ui::classic_frontend(cx) { 0. } else { 26. };
    let fit_height =
        // Workshop reserves 40px chrome, 32px page top, a 35px heading,
        // 16px gap, 56px footer, 8px canvas bottom and 64px camera margins.
        // At 760px the footer wraps, adding a second 34px row and an 8px gap.
        (window.viewport_size().height.as_f32() - bottom_clearance - notice_height - if workshop {
            if window.viewport_size().width.as_f32() <= 760. { 293. } else { 251. }
        } else { 215. }).max(160.);
    let height = if workshop {
        fit_height + 64.
    } else {
        fit_height
    };
    let part = if workshop && !model.workshop_part_focus { AppearancePartId::Overview } else { model.active_part.canonical() };
    let pose = model.camera;
    let active = pose.exploded_3d;
    let original_fitting = if workshop {
        // availableEditorRect leaves 12px, then fitEditorCamera adds 20px.
        ((width - 64.).max(1.) / source_width).min((height - 64.).max(1.) / source_height)
    } else {
        // The rulers are inset 24/24/10 in the outer preview; the scene uses
        // the original 12px camera margin + 20px fitting margin on each side.
        ((width - 16.) / source_width).min((height - 30.) / source_height)
    };
    let mut scale = original_fitting;
    let anchor = state.read(cx).flat_wheel_center;
    let tilt = if cx.reduce_motion() {
        [0., 0.]
    } else {
        state.read(cx).hover_tilt
    };
    let mut camera = PreviewCamera {
        yaw: if active {
            (pose.yaw_deg as f32 + tilt[0]).clamp(-60., 60.)
        } else {
            0.
        },
        pitch: if active {
            (pose.pitch_deg as f32 + tilt[1]).clamp(-30., 30.)
        } else {
            0.
        },
        zoom: pose.zoom as f32,
        spacing: if active { pose.spacing_px as f32 } else { 0. },
        center: [anchor[0],anchor[1]-if workshop{0.}else{7.}],
    };
    if active {
        // Fit the actual projected shell and the elevated title/player edges in the
        // unoccluded space, independently of the currently selected inspector region.
        let raw = PreviewCamera {
            zoom: 1.,
            center: [0., 0.],
            yaw: pose.yaw_deg as f32,
            pitch: pose.pitch_deg as f32,
            ..camera
        };
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        let mut extend = |r: ShellRect, d: f32| {
            for (x, y) in [
                (r.x, r.y),
                (r.x + r.width, r.y),
                (r.x, r.y + r.height),
                (r.x + r.width, r.y + r.height),
            ] {
                let v = raw.project(
                    [x - source_width * 0.5, y - source_height * 0.5],
                    d,
                    1.,
                    [0., 0.],
                );
                for axis in 0..2 {
                    min[axis] = min[axis].min(v[axis]);
                    max[axis] = max[axis].max(v[axis]);
                }
            }
        };
        extend(
            ShellRect {
                x: 0.,
                y: 0.,
                width: source_width,
                height: source_height,
            },
            0.,
        );
        for region in &state.read(cx).regions {
            extend(region.bounds, region.depth);
        }
        scale = ((width - 76. - 40.).max(20.) / (max[0] - min[0]).max(1.))
            .min((height - 116. - 40.).max(20.) / (max[1] - min[1]).max(1.));
        camera.center = [
            anchor[0] + 38. - (min[0] + max[0]) * 0.5 * scale * camera.zoom,
            anchor[1] - 58. - if workshop {0.}else{8.} - (min[1] + max[1]) * 0.5 * scale * camera.zoom,
        ];
    }
    let player_target = model.player_preview_target.clone();
    let selected_region = state
        .read(cx)
        .regions
        .iter()
        .find(|region| region.part == part)
        .copied()
        .map(|mut region| {
            if workshop && part == AppearancePartId::InnerPanel {
                region.bounds = ShellRect { x: 0., y: 0., width: source_width, height: source_height };
            }
            if part == AppearancePartId::PlayerPage
                && player_target != "stage"
                && let Some(bounds) = state.read(cx).player_regions.get(player_target.as_str())
            {
                region.bounds = *bounds;
            }
            region
        });
    if !active
        && (matches!(
            part,
            AppearancePartId::Card
                | AppearancePartId::Controls
                | AppearancePartId::Navigation
                | AppearancePartId::Material
                | AppearancePartId::PlayerBar
        ) || (part == AppearancePartId::PlayerPage && player_target != "stage"))
    {
        if let Some(region) = selected_region {
            let r = region.bounds;
            let fit = if workshop {
                // Match availableEditorRect + fitEditorCamera: a 12px viewport
                // inset, then up to 20px fitting padding, with absolute 2x scale.
                let available = [(width - 24.).max(1.), (height - 24.).max(1.)];
                let padding = 20_f32.min(available[0] / 8.).min(available[1] / 8.);
                let target_scale = 2_f32
                    .min((available[0] - padding * 2.) / r.width.max(1.))
                    .min((available[1] - padding * 2.) / r.height.max(1.))
                    .max(0.001);
                target_scale / scale
            } else {
                ((width * 0.94) / (r.width * scale))
                    .min((height * 0.78) / (r.height * scale))
                    .clamp(1., 2.3)
            };
            camera.zoom *= fit;
            let c = camera.project(
                [
                    r.x + r.width * 0.5 - source_width * 0.5,
                    r.y + r.height * 0.5 - source_height * 0.5,
                ],
                region.depth,
                scale,
                [0., 0.],
            );
            camera.center = [-c[0], -c[1]];
        }
    }
    let (camera, moving) = state.update(cx, |s, _| s.camera(camera));
    if moving {
        window.request_animation_frame();
    }
    let s = state.read(cx);
    let selected = selected_region
        .filter(|_| part != AppearancePartId::PlayerPage || player_target != "stage");
    let polygon = selected.map(|region| {
        let r = region.bounds;
        [
            [r.x, r.y],
            [r.x + r.width, r.y],
            [r.x + r.width, r.y + r.height],
            [r.x, r.y + r.height],
        ]
        .map(|p| {
            camera.project(
                [p[0] - source_width * 0.5, p[1] - source_height * 0.5],
                if active { region.depth } else { 0. },
                scale,
                [width * 0.5, height * 0.5],
            )
        })
    });
    // The flat Workshop mask is attached to the source document. Empty canvas
    // outside that document stays in the editor's confirmed appearance.
    let mask_outer=if workshop&&!active{
        [[0.,0.],[source_width,0.],[source_width,source_height],[0.,source_height]].map(|p|camera.project([p[0]-source_width*0.5,p[1]-source_height*0.5],0.,scale,[width*0.5,height*0.5]))
    }else{[[0.,0.],[width,0.],[width,height],[0.,height]]};
    let tool_anchor = polygon
        .filter(|_| part != AppearancePartId::InnerPanel)
        .map(|p| {
            let left = p.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let right = p.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
            let top = p.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
            let bottom = p.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
            [left, top, right - left, bottom - top]
        });
    let surface: Arc<dyn CustomGpuSurface> = Arc::new(PreviewSurface {
        cache: s.cache.clone(),
        revision: s.revision,
        planes: if camera.spacing.abs() > 0.01 {
            s.layers.clone()
        } else {
            s.full.clone()
        },
        camera: PreviewCamera {
            zoom: camera.zoom * scale / (width / source_width).min(height / source_height),
            ..camera
        },
        logical_size: [width, height],
        corner_radius: if active { 0. } else {
            outer_radius * s.full.first().map_or(1., |plane| plane.width as f32 / source_width)
        },
    });
    let bounds = s.stage.clone();
    let wheel_state = state.clone();
    let wheel_bounds = bounds.clone();
    let capture_bounds = bounds.clone();
    let layout_hit = s.stage_hit.clone();
    let down = state.clone();
    let movement = state.clone();
    let up = state.clone();
    let select = actions.on_select_part.clone();
    let orbit = actions.on_update_camera.clone();
    let zoom = orbit.clone();
    let error = s.error.clone();
    let preview_frame = if let Some(message) = &error {
        Some(Err(message.clone()))
    } else if !s.full.is_empty() && s.captured_generation == s.generation && !moving {
        Some(Ok(()))
    } else {
        None
    };
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let observation = [
            s.source_draws as f32,
            s.revision as f32,
            s.generation as f32,
            s.hidden.is_some() as u8 as f32,
        ];
        let source_viewport = s.source_viewport;
        let captured_workshop = s.captured_workshop;
        let captured_generation = s.captured_generation;
        let captured_player = s.captured_player_mode.zip(s.regions.iter().find(|r|r.part==AppearancePartId::PlayerBar).map(|r|r.bounds));
        let marks = s
            .regions
            .iter()
            .map(|region| {
                let r = region.bounds;
                let center = [width * 0.5, height * 0.5];
                let corners = [
                    [r.x, r.y],
                    [r.x + r.width, r.y],
                    [r.x, r.y + r.height],
                    [r.x + r.width, r.y + r.height],
                ]
                .map(|p| {
                    camera.project(
                        [p[0] - source_width * 0.5, p[1] - source_height * 0.5],
                        if active { region.depth } else { 0. },
                        scale,
                        center,
                    )
                });
                (
                    format!("appearance-preview-part-{}", region.part.meta().key),
                    corners,
                )
            })
            .collect::<Vec<_>>();
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
            audit
                .elements
                .insert("appearance-native-state".into(), vec![observation]);
            audit.elements.insert(
                "appearance-native-camera".into(),
                vec![[anchor[0], anchor[1], scale, observation[0]]],
            );
            audit
                .elements
                .insert("appearance-native-viewport".into(), vec![source_viewport]);
            let context: gpui::Rgba = context_color.into();
            audit.elements.insert("appearance-media-context-color".into(), vec![[context.r, context.g, context.b, context.a]]);
            audit.elements.retain(|name, _| !name.starts_with("appearance-workshop-captured-"));
            if let Some((surface, state)) = captured_workshop {
                audit.elements.insert(format!("appearance-workshop-captured-{}-{}", surface.as_str(), state.as_str()), vec![[observation[0], observation[1], captured_generation as f32, observation[2]]]);
            }
            audit.elements.retain(|name, _| !name.starts_with("appearance-workshop-player-host-"));
            if let Some((mode, bounds)) = captured_player {
                audit.elements.insert(format!("appearance-workshop-player-host-{mode}"), vec![[bounds.x,bounds.y,bounds.width,bounds.height]]);
            }
            for (name, corners) in marks {
                audit.elements.insert(
                    name,
                    vec![[corners[0][0], corners[0][1], corners[3][0], corners[3][1]]],
                );
            }
        });
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
            for id in [
                "workshop-layer-selection",
                "workshop-layer-grip",
                "workshop-experience-check",
                "workshop-experience-value",
            ] {
                a.elements.remove(id);
            }
        });
    }
    let editor_overlay = canvas_edit::overlay(
        &state,
        model,
        actions,
        camera,
        scale,
        [width, height],
        [source_width, source_height],
        cx,
    );
    let experience = settings_preview::interaction(
        &state,
        model,
        camera,
        scale,
        [width, height],
        [source_width, source_height],
        cx,
    );
    let editor_palette = ActiveThemeState::for_window(window, cx)
        .map(|t| &t.palette)
        .unwrap_or(&confirmed.palette)
        .clone();
    let rulers = if active {
        camera_rulers::controls(pose, &state, actions, &editor_palette, width, height, cx)
    } else {
        Vec::new()
    };
    let hover_state = state.clone();
    let hover_bounds = bounds.clone();
    let key_state = state.clone();
    let key_cb = zoom.clone();
    let focus = state.read(cx).camera_focus.clone();
    let mouse_focus = focus.clone();

    div()
        .relative()
        .when(!workshop, |d| d.top(px(7.)))
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .id("appearance-native-stage")
        .track_focus(&focus)
        .tab_index(0)
        .tab_stop(true)
        .on_key_down(move |e, w, cx| {
            let k = &e.keystroke;
            if k.modifiers.control || k.modifiers.platform || k.modifiers.alt {
                return;
            }
            let mut p = pose;
            let mut delta = [0., 0.];
            match k.key.as_str() {
                "+" | "=" => p.zoom = (p.zoom * 1.25).clamp(0.35, 4.),
                "-" => p.zoom = (p.zoom * 0.8).clamp(0.35, 4.),
                "0" => {
                    p.zoom = 1.;
                    key_state.update(cx, |s, _| s.flat_wheel_center = [0., 0.]);
                }
                "left" => delta[0] = 32.,
                "right" => delta[0] = -32.,
                "up" => delta[1] = 32.,
                "down" => delta[1] = -32.,
                _ => return,
            }
            key_state.update(cx, |s, _| {
                s.flat_wheel_center[0] += delta[0];
                s.flat_wheel_center[1] += delta[1]
            });
            if let Some(cb) = &key_cb {
                cb(p, w, cx)
            }
            w.refresh();
            cx.stop_propagation();
        })
        .child(gpui::surface(surface).absolute().inset_0().size_full())
        .when_some(polygon, |d, polygon| {
            d.child(
                canvas(
                    |b, _, _| b,
                    move |b, _, w, _| {
                        let point =
                            |p: [f32; 2]| gpui::point(b.origin.x + px(p[0]), b.origin.y + px(p[1]));
                        if part != AppearancePartId::InnerPanel {
                            let mask = if workshop && !active {
                                let pad = 10. * scale * camera.zoom;
                                [
                                    [polygon[0][0] - pad, polygon[0][1] - pad],
                                    [polygon[1][0] + pad, polygon[1][1] - pad],
                                    [polygon[2][0] + pad, polygon[2][1] + pad],
                                    [polygon[3][0] - pad, polygon[3][1] + pad],
                                ]
                            } else { polygon };
                            let edges = [
                                [mask_outer[0], mask_outer[1], mask[1], mask[0]],
                                [mask_outer[1], mask_outer[2], mask[2], mask[1]],
                                [mask_outer[2], mask_outer[3], mask[3], mask[2]],
                                [mask_outer[3], mask_outer[0], mask[0], mask[3]],
                            ];
                            for points in edges {
                                let mut path = PathBuilder::fill();
                                path.move_to(point(points[0]));
                                for p in &points[1..] {
                                    path.line_to(point(*p));
                                }
                                path.close();
                                if let Ok(path) = path.build() {
                                    let document_clip=(workshop&&!active).then(||ContentMask{bounds:Bounds::new(point(mask_outer[0]),size(px(mask_outer[1][0]-mask_outer[0][0]),px(mask_outer[3][1]-mask_outer[0][1])))});
                                    w.with_content_mask(document_clip,|w|w.paint_path(path, context_color.opacity(0.6)));
                                }
                            }
                        }
                        if workshop && !active {
                            let inner = part == AppearancePartId::InnerPanel;
                            let line = if confirmed.palette.is_dark { rgb(0xdedede) } else { rgb(0x4d5056) };
                            w.paint_quad(quad(
                                Bounds::new(point(polygon[0]), size(px(polygon[1][0] - polygon[0][0]), px(polygon[3][1] - polygon[0][1]))),
                                px(if inner { 10. * scale * camera.zoom } else { 6. }),
                                transparent_black(), px(if inner { 1. } else { 2. }),
                                Hsla::from(line).opacity(if inner { 0.28 } else { 0.7 }), BorderStyle::Solid,
                            ));
                            return;
                        }
                        let mut path = PathBuilder::stroke(px(1.5));
                        path.move_to(point(polygon[0]));
                        for p in &polygon[1..] {
                            path.line_to(point(*p));
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            w.paint_path(path, confirmed.palette.fg_muted.opacity(0.8));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
        .child(
            canvas(
                move |b, w, cx| {
                    layout_hit.set(Some(w.insert_hitbox(b, HitboxBehavior::Normal).id));
                    *capture_bounds.borrow_mut() = b;
                    twilight_ui::audit::record("appearance-preview-stage".into(), vec![b], cx);
                },
                move |bounds, _, _, cx| {
                    use super::super::tour::PreviewFrame;
                    if !bounds.is_empty() && cx.try_global::<PreviewFrame>().is_some() {
                        cx.global_mut::<PreviewFrame>().0 = preview_frame;
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            w.focus(&mouse_focus, cx);
            down.update(cx, |s, _| {
                s.drag = Some(e.position);
                s.pan_distance = 0.;
                s.hover_tilt = [0., 0.];
            });
        })
        .on_mouse_move(move |e, w, cx| {
            if e.pressed_button != Some(MouseButton::Left) {
                if active && !cx.reduce_motion() {
                    let b = *hover_bounds.borrow();
                    let x = (e.position.x - b.origin.x).as_f32();
                    let y = (e.position.y - b.origin.y).as_f32();
                    let t = if x >= 100. && x <= width && y >= 0. && y < height - 116. {
                        [(2. * x / width - 1.) * 6., (1. - 2. * y / height) * 4.]
                    } else {
                        [0., 0.]
                    };
                    movement.update(cx, |s, _| {
                        if s.hover_tilt != t {
                            s.hover_tilt = t;
                            w.refresh();
                        }
                    });
                }
                return;
            }
            movement.update(cx, |s, _| {
                if let Some(last) = s.drag {
                    let dx = (e.position.x - last.x).as_f32();
                    let dy = (e.position.y - last.y).as_f32();
                    if s.pan_distance > 0. || dx.hypot(dy) >= 4. {
                        if s.pan_distance == 0.
                            && let Some(hit) = s.stage_hit.get()
                        {
                            w.capture_pointer(hit)
                        }
                        s.pan_distance += dx.hypot(dy);
                        s.drag = Some(e.position);
                        s.flat_wheel_center[0] += dx;
                        s.flat_wheel_center[1] += dy;
                        w.refresh();
                    }
                }
            });
        })
        .on_mouse_up(MouseButton::Left, move |e, w, cx| {
            let clicked = up.update(cx, |s, _| s.drag.take().is_some() && s.pan_distance < 4.);
            if !clicked {
                if up.read(cx).pan_distance >= 4. {
                    w.release_pointer();
                }
                return;
            }
            let b = *bounds.borrow();
            let p = [
                e.position.x.as_f32() - b.origin.x.as_f32(),
                e.position.y.as_f32() - b.origin.y.as_f32(),
            ];
            let s = up.read(cx);
            for region in s.regions.iter().rev() {
                let depth = if active { region.depth } else { 0. };
                if let Some(local) = camera.unproject(p, depth, scale, [width * 0.5, height * 0.5])
                    && region.bounds.contains_point(
                        local[0] + source_width * 0.5,
                        local[1] + source_height * 0.5,
                    )
                {
                    if let Some(cb) = &select {
                        cb(
                            if part == AppearancePartId::InnerPanel && region.part == part {
                                AppearancePartId::Overview
                            } else {
                                region.part
                            },
                            w,
                            cx,
                        );
                    }
                    break;
                }
            }
        })
        .on_hover(move |inside, w, cx| {
            if !inside {
                hover_state.update(cx, |s, _| {
                    s.hover_tilt = [0., 0.];
                });
                w.refresh();
            }
        })
        .on_scroll_wheel(move |e, w, cx| {
            let delta = e.delta.pixel_delta(px(16.)).y.as_f32();
            let mut next = pose;
            next.zoom =
                (pose.zoom * (-(delta.clamp(-160., 160.)) as f64 * 0.002).exp()).clamp(0.35, 4.);
            {
                let b = *wheel_bounds.borrow();
                let p = [
                    (e.position.x - b.origin.x).as_f32() - width / 2.,
                    (e.position.y - b.origin.y).as_f32() - height / 2.,
                ];
                let ratio = (next.zoom / pose.zoom) as f32;
                wheel_state.update(cx, |s, _| {
                    s.flat_wheel_center = [
                        p[0] + (anchor[0] - p[0]) * ratio,
                        p[1] + (anchor[1] - p[1]) * ratio,
                    ]
                });
            }
            if let Some(cb) = &zoom {
                cb(next, w, cx);
            }
            cx.stop_propagation();
        })
        .children(experience)
        .children(editor_overlay)
        .when_some(error, |d, error| {
            d.child(
                div()
                    .absolute()
                    .left(px(12.))
                    .bottom(px(12.))
                    .text_size(px(12.))
                    .text_color(rgb(0xb42318))
                    .child(error),
            )
        })
        .when_some(tools, |d, child| {
            d.child(
                twilight_ui::workspaces::appearance_workspace::AppearanceContextTools {
                    child,
                    selection: tool_anchor,
                    stage_size: [width, height],
                },
            )
        })
        .children(rulers)
        .into_any_element()
}
