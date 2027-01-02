//! GPUI element wrappers for all 4 `twilight-gpu-fx` GPU shader pipelines:
//! - [`LiquidGlassBox`]: Dual-Kawase backdrop blur + corner-refraction / RGB aberration + edge specular.
//! - [`FluidBackdropView`]: 4-pass OkLab fluid shader backdrop with phase integrator & transitions.
//! - [`LyricFxLine`] & [`LyricFxLineSurface`]: AMLL spring physics + DX11 blur/karaoke sweep surface.
//! - [`MvVideoView`]: BT.709 NV12/RGBA MV video shader compositor.

use crate::theme_cx::ActiveThemeState;
#[cfg(windows)]
use anyhow::Result;
#[cfg(windows)]
use gpui::Dx11SurfaceContext;
#[cfg(windows)]
use twilight_gpu_fx::Dx11LyricFxRenderer;
use gpui::{
    AnyElement, App, BoxShadow, CustomGpuSurface, ElementId, Hsla,
    IntoElement, MouseMoveEvent, ObjectFit, ParentElement, Pixels,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, canvas, div, px, surface,
};
use parking_lot::Mutex;
use std::sync::Arc;
use twilight_gpu_fx::{
    DEFAULT_WORD_FADE_WIDTH, FluidBackdropState, FluidBackdropSurface,
    FluidCoverTransition, FluidPhaseIntegrator, KaraokeMaskKeyframe, KaraokeMaskPlan,
    LYRIC_BG_SCALE_SPRING, LYRIC_OPACITY_FUTURE, LYRIC_OPACITY_PAST, LYRIC_OPACITY_PRESENTED,
    LYRIC_OPACITY_SINGING, LYRIC_POS_Y_SPRING, LYRIC_SCALE_ACTIVE, LYRIC_SCALE_BACKGROUND,
    LYRIC_SCALE_INACTIVE, LYRIC_SCALE_PRESENTED, LYRIC_SCALE_SPRING, LiquidGlassPointerState,
    LiquidGlassQuality, LiquidGlassSurface, LiquidGlassSurfaceParams, LiquidGlassVariant,
    LyricDirection, LyricSpring, LyricVoiceRole,
    MasteredFluidCover, MvDecodedPixels, MvDisplayMode, MvVideoSurface, blur_px_for_distance,
};

#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11ShaderResourceView,
};

/// Blur the scene beneath the parent without changing its colours or intercepting input.
/// Apply before the scrim and dialog controls. A zero sigma omits the GPU surface.
#[derive(IntoElement)]
pub struct BackdropBlur {
    id: ElementId,
    sigma: Pixels,
    radius: Pixels,
    saturation: f32,
    clamp_to_bounds: bool,
}
impl BackdropBlur {
    pub fn new(id: impl Into<ElementId>, sigma: Pixels) -> Self {
        Self {
            id: id.into(),
            sigma,
            radius: px(0.),
            saturation: 1.,
            clamp_to_bounds: false,
        }
    }
    pub fn rounded_filter(mut self, radius: Pixels, saturation: f32) -> Self {
        self.radius = radius;
        self.saturation = saturation;
        self
    }
    /// Repeat this surface's edge samples instead of reading neighbouring scene
    /// pixels. Use for a self-contained painted layer, not general CSS isolation.
    pub fn clamp_to_bounds(mut self) -> Self {
        self.clamp_to_bounds = true;
        self
    }
}
impl RenderOnce for BackdropBlur {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};
        let sigma = f32::from(self.sigma) * window.scale_factor();
        if !sigma.is_finite() || (sigma <= 0.0 && self.saturation == 1.) {
            return div().absolute().into_any_element();
        }
        let cache = window.use_keyed_state(self.id, cx, |_, _| BackdropBlurCache::default());
        let fx: Arc<dyn CustomGpuSurface> = Arc::new(
            BackdropBlurSurface::new(sigma, cache.read(cx).clone()).rounded_filter(
                f32::from(self.radius) * window.scale_factor(),
                self.saturation,
            ).clamp_to_bounds(self.clamp_to_bounds),
        );
        surface(fx)
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element()
    }
}

/// Dual-Kawase + optical refraction container powered by [`LiquidGlassSurface`].
#[derive(IntoElement)]
pub struct LiquidGlassBox {
    id: Option<ElementId>,
    surface: Option<Arc<LiquidGlassSurface>>,
    params_override: Option<LiquidGlassSurfaceParams>,
    pointer: Option<LiquidGlassPointerState>,
    sampled_luminance: Option<f64>,
    tint_override: Option<[f32; 3]>,
    variant: Option<LiquidGlassVariant>,
    quality: Option<LiquidGlassQuality>,
    follow_pointer: Option<bool>,
    enabled: Option<bool>,
    corner_radius: Pixels,
    border_width: Pixels,
    border_color: Option<Hsla>,
    shadows: Option<Vec<BoxShadow>>,
    fallback_bg: Option<Hsla>,
    reading: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl LiquidGlassBox {
    /// The shader draws the polished rim. A layout border would inset it twice.
    pub fn floating(id: impl Into<ElementId>, radius: Pixels) -> Self {
        Self::new()
            .id(id)
            .corner_radius(radius)
            .border_width(px(0.0))
            .variant(LiquidGlassVariant::Floating)
    }

    /// Text-heavy popovers share one quiet lens, even while the pointer crosses rows.
    pub fn reading_panel(id: impl Into<ElementId>, radius: Pixels) -> Self {
        Self { reading: true, ..Self::floating(id, radius).follow_pointer(false) }
    }

    /// Creates an empty [`LiquidGlassBox`] sized by caller style (defaults to `16px` radius).
    pub fn new() -> Self {
        Self {
            id: None,
            surface: None,
            params_override: None,
            pointer: None,
            sampled_luminance: None,
            tint_override: None,
            variant: None,
            quality: None,
            follow_pointer: None,
            enabled: None,
            reading: false,
            corner_radius: px(16.0),
            border_width: px(1.0),
            border_color: None,
            shadows: None,
            fallback_bg: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Assigns an explicit element ID used to key persistent D3D11 FBO & pointer-bounds state.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Reuses a caller-retained [`LiquidGlassSurface`] so Kawase FBO caches persist across frames.
    pub fn surface(mut self, surface: Arc<LiquidGlassSurface>) -> Self {
        self.surface = Some(surface);
        self
    }

    /// Supplies explicit GPU parameters instead of reading [`ActiveThemeState`].
    pub fn params(mut self, params: LiquidGlassSurfaceParams) -> Self {
        self.params_override = Some(params);
        self
    }

    /// Updates specular/rim highlight UV & proximity.
    pub fn pointer(mut self, pointer: LiquidGlassPointerState) -> Self {
        self.pointer = Some(pointer);
        self
    }

    /// Overrides sampled backdrop Rec.709 luminance (`0.0..=1.0`).
    pub fn sampled_luminance(mut self, luminance: f64) -> Self {
        self.sampled_luminance = Some(luminance.clamp(0.0, 1.0));
        self
    }

    /// Overrides glass tint RGB (`0.0..=1.0`).
    pub fn tint_override(mut self, rgb: [f32; 3]) -> Self {
        self.tint_override = Some(rgb);
        self
    }

    /// Selects the optical variant independently of the quality tier.
    pub fn variant(mut self, variant: LiquidGlassVariant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Selects the shared compositor quality tier.
    pub fn quality(mut self, quality: LiquidGlassQuality) -> Self {
        self.quality = Some(quality);
        self
    }

    /// Enables or disables interactive pointer highlight tracking.
    pub fn follow_pointer(mut self, follow: bool) -> Self {
        self.follow_pointer = Some(follow);
        self
    }

    /// Forces Liquid Glass GPU optics on/off (`false` paints card fallback surface only).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = Some(enabled);
        self
    }

    /// Sets uniform corner radius matching the optical bezel corner solver.
    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Overrides border width around the glass edge (`0px` disables hairline stroke).
    pub fn border_width(mut self, width: Pixels) -> Self {
        self.border_width = width;
        self
    }

    /// Overrides the subtle glass border stroke color.
    pub fn border_color(mut self, color: impl Into<Hsla>) -> Self {
        self.border_color = Some(color.into());
        self
    }

    /// Overrides elevation shadow list.
    pub fn box_shadows(mut self, shadows: Vec<BoxShadow>) -> Self {
        self.shadows = Some(shadows);
        self
    }

    /// Overrides fallback card background when Liquid Glass is disabled.
    pub fn fallback_bg(mut self, color: impl Into<Hsla>) -> Self {
        self.fallback_bg = Some(color.into());
        self
    }
}

impl Default for LiquidGlassBox {
    fn default() -> Self {
        Self::new()
    }
}

impl ParentElement for LiquidGlassBox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for LiquidGlassBox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for LiquidGlassBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(window, cx);
        let pointer = self.pointer.unwrap_or_default();

        let sampled_luminance = self.sampled_luminance;
        let tint_override = self.tint_override;
        let follow_override = self.follow_pointer;
        let variant_override = self.variant;
        let quality_override = self.quality;
        let params_override = self.params_override;

        let mut params = if let Some(p) = params_override {
            p
        } else if variant_override == Some(LiquidGlassVariant::Floating) {
            let tone = theme.map_or(twilight_gpu_fx::MaterialTone::Dark, ActiveThemeState::material_tone);
            ActiveThemeState::chrome_glass_params(theme, tone, true, None)
        } else if let Some(t) = theme {
            t.liquid_glass_surface_params(pointer, sampled_luminance)
        } else {
            LiquidGlassSurfaceParams {
                pointer,
                sampled_luminance,
                ..Default::default()
            }
        };
        if self.pointer.is_some() {
            params.pointer = pointer;
        }
        if let Some(rgb) = tint_override {
            params.tint_override = Some(rgb);
        }
        if let Some(follow) = follow_override {
            params.settings.follow_pointer = follow;
        }
        if let Some(variant) = variant_override {
            params.variant = variant;
        }
        if let Some(quality) = quality_override {
            params.quality = quality;
        }
        if self.reading {
            for t in [&mut params.settings.light, &mut params.settings.dark] {
                t.displacement_scale *= 0.46;
            }
        }

        let border_color = self
            .border_color
            .or_else(|| theme.map(|t| t.palette.glass_border))
            .unwrap_or_else(|| Hsla::white().opacity(0.14));
        let shadows = self
            .shadows
            .or_else(|| theme.map(|t| t.palette.glass_shadow.clone()))
            .unwrap_or_default();
        let fallback_bg = self
            .fallback_bg
            .or_else(|| theme.map(|t| t.palette.glass_bg))
            .unwrap_or_else(|| Hsla::black().opacity(0.68));

        let glass_enabled = self.enabled.unwrap_or(true);
        let follow = params.settings.follow_pointer;


        // Backgrounds (notably the sidebar) must stay absolute, outside flex layout.
        let mut root = div();
        *root.style() = self.style;
        root = root.overflow_hidden().rounded(self.corner_radius);
        if self.border_width > px(0.0) {
            root = root.border(self.border_width).border_color(border_color);
        }
        if !shadows.is_empty() {
            root = root.shadow(shadows);
        }

        if glass_enabled {
            let glass = self.surface.unwrap_or_else(|| {
                let key = self.id.unwrap_or_else(|| ElementId::Name("liquid-glass-box-state".into()));
                window.use_keyed_state(key, cx, |_, _| Arc::new(LiquidGlassSurface::new(params.clone())))
                    .read(cx).clone()
            });
            let radius = self.corner_radius;
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if follow {
                            let pos = window.mouse_position();
                            let inside = bounds.contains(&pos);
                            if inside {
                                params.pointer = LiquidGlassPointerState::from_pointer_in_rect(
                                    pos.x.as_f32(), pos.y.as_f32(),
                                    bounds.left().as_f32(), bounds.top().as_f32(),
                                    bounds.size.width.as_f32(), bounds.size.height.as_f32(),
                                );
                            }
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, _| {
                                if phase.bubble() && (inside || bounds.contains(&ev.position)) {
                                    w.refresh();
                                }
                            });
                        }
                        glass.update_params(params);
                        window.paint_custom_surface(bounds, gpui::Corners::all(radius), glass);
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            );
        } else {
            root = root.bg(fallback_bg);
        }

        for child in self.children {
            root = root.child(child);
        }

        root
    }
}

/// Animated 4-pass OkLab fluid shader backdrop element wrapping [`FluidBackdropSurface`].
#[derive(IntoElement)]
pub struct FluidBackdropView {
    surface: Option<Arc<FluidBackdropSurface>>,
    state: Option<FluidBackdropState>,
    animate: bool,
    fallback_color: Option<Hsla>,
    corner_radius: Pixels,
    style: StyleRefinement,
}

impl FluidBackdropView {
    /// Creates a fluid backdrop element filling its parent unless sized via [`Styled`].
    pub fn new() -> Self {
        Self {
            surface: None,
            state: None,
            animate: false,
            fallback_color: None,
            corner_radius: px(0.0),
            style: StyleRefinement::default(),
        }
    }

    /// Binds a persistent [`FluidBackdropSurface`] across frames.
    pub fn surface(mut self, surface: Arc<FluidBackdropSurface>) -> Self {
        self.surface = Some(surface);
        self
    }

    /// Updates the uniform state uploaded before painting.
    pub fn state(mut self, state: FluidBackdropState) -> Self {
        self.state = Some(state);
        self
    }

    /// Convenience helper combining [`FluidPhaseIntegrator`] & [`FluidCoverTransition`].
    pub fn from_integrator(
        mut self,
        integrator: &FluidPhaseIntegrator,
        transition: &FluidCoverTransition,
        tone: twilight_gpu_fx::MaterialTone,
        opacity: f32,
    ) -> Self {
        let phase_state = integrator.state();
        self.state = Some(FluidBackdropState {
            prev_cover: transition.prev_cover().clone(),
            curr_cover: transition.curr_cover().clone(),
            phase: phase_state.phase as f32,
            swell: phase_state.swell as f32,
            transition: transition.progress(),
            tone,
            opacity: opacity.clamp(0.0, 1.0),
        });
        self
    }

    /// Requests next animation frame while active playback / transition motion is live.
    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }

    /// Sets corner rounding applied to the DX11 fluid quad.
    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Overrides the solid fallback color behind the shader quad.
    pub fn fallback_color(mut self, color: impl Into<Hsla>) -> Self {
        self.fallback_color = Some(color.into());
        self
    }
}

impl Default for FluidBackdropView {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for FluidBackdropView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for FluidBackdropView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let fallback_bg = self
            .fallback_color
            .or_else(|| theme.map(|_| twilight_gpu_fx::default_fluid_tint()))
            .unwrap_or_else(twilight_gpu_fx::default_fluid_tint);

        let surface_arc = match (self.surface, self.state) {
            (Some(surf), Some(st)) => {
                surf.update_state(st);
                surf
            }
            (Some(surf), None) => surf,
            (None, Some(st)) => Arc::new(FluidBackdropSurface::new(st)),
            (None, None) => {
                let mut st = FluidBackdropState::default();
                if let Some(t) = theme {
                    st.tone = t.material_tone();
                }
                Arc::new(FluidBackdropSurface::new(st))
            }
        };

        if self.animate && !cx.reduce_motion() {
            window.request_animation_frame();
        }

        let mut container = div().relative().overflow_hidden().bg(fallback_bg);
        *container.style() = self.style;
        if self.corner_radius > px(0.0) {
            container = container.rounded(self.corner_radius);
        }

        let dyn_surface: Arc<dyn CustomGpuSurface> = surface_arc;
        container.child(surface(dyn_surface).size_full().rounded(self.corner_radius))
    }
}

/// Triplet of critically-damped AMLL lyric springs (`pos_y`, `scale`, `bg_scale`).
#[derive(Debug, Clone)]
pub struct LyricLineSprings {
    pub pos_y: LyricSpring,
    pub scale: LyricSpring,
    pub bg_scale: LyricSpring,
}

impl LyricLineSprings {
    /// Initializes springs at a resting vertical offset and default inactive scale (`100%` / `75%`).
    pub fn new(initial_top_px: f64, is_background: bool) -> Self {
        let scale_init = if is_background {
            LYRIC_SCALE_BACKGROUND
        } else {
            LYRIC_SCALE_INACTIVE
        };
        Self {
            pos_y: LyricSpring::new(initial_top_px, LYRIC_POS_Y_SPRING),
            scale: LyricSpring::new(scale_init, LYRIC_SCALE_SPRING),
            bg_scale: LyricSpring::new(LYRIC_SCALE_BACKGROUND, LYRIC_BG_SCALE_SPRING),
        }
    }

    /// Sets target position (`top_px`) and target focus scale with AMLL cascade stagger `delay_sec`.
    pub fn set_targets(
        &mut self,
        top_px: f64,
        scale_percent: f64,
        bg_scale_percent: f64,
        delay_sec: f64,
    ) {
        self.pos_y.set_target_position(top_px, delay_sec);
        self.scale.set_target_position(scale_percent, 0.0);
        self.bg_scale.set_target_position(bg_scale_percent, 0.0);
    }

    /// Advances all three springs by `delta_seconds`; returns `true` while still animating.
    pub fn step(&mut self, delta_seconds: f64) -> bool {
        self.pos_y.update(delta_seconds);
        self.scale.update(delta_seconds);
        self.bg_scale.update(delta_seconds);
        !self.arrived()
    }

    /// Returns `true` when every spring has settled onto its target.
    pub fn arrived(&self) -> bool {
        self.pos_y.arrived() && self.scale.arrived() && self.bg_scale.arrived()
    }
}

/// CPU-rasterized RGBA glyph/word bitmap payload for [`LyricFxLineSurface`].
#[derive(Debug, Clone)]
pub struct LyricWordGpuBitmap {
    pub cache_key: String,
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Arc<[u8]>,
}

/// Mutable GPU shader state for [`LyricFxLineSurface`].
#[derive(Debug, Clone)]
pub struct LyricFxLineSurfaceState {
    pub bitmap: Option<LyricWordGpuBitmap>,
    pub blur_px: f32,
    pub karaoke_plan: Option<KaraokeMaskPlan>,
    pub elapsed_ms: f64,
    pub scale_percent: f64,
    pub sung_color: [f32; 4],
    pub unsung_color: [f32; 4],
    pub glow_alpha: f32,
}

impl Default for LyricFxLineSurfaceState {
    fn default() -> Self {
        Self {
            bitmap: None,
            blur_px: 0.0,
            karaoke_plan: None,
            elapsed_ms: 0.0,
            scale_percent: LYRIC_SCALE_INACTIVE,
            sung_color: [1.0, 1.0, 1.0, 1.0],
            unsung_color: [1.0, 1.0, 1.0, 0.42],
            glow_alpha: 0.0,
        }
    }
}

/// GPUI [`CustomGpuSurface`] bridging `twilight-gpu-fx` [`Dx11LyricFxRenderer`]
/// (13-tap distance blur cache + continuous linear-alpha karaoke sweep shader).
#[derive(Debug)]
pub struct LyricFxLineSurface {
    state: Mutex<LyricFxLineSurfaceState>,
    #[cfg(target_os = "windows")]
    renderer: Mutex<Option<Dx11LyricFxRenderer>>,
    #[cfg(target_os = "windows")]
    cached_device: Mutex<usize>,
}

impl LyricFxLineSurface {
    pub fn new(state: LyricFxLineSurfaceState) -> Self {
        Self {
            state: Mutex::new(state),
            #[cfg(target_os = "windows")]
            renderer: Mutex::new(None),
            #[cfg(target_os = "windows")]
            cached_device: Mutex::new(0),
        }
    }

    pub fn update_state(&self, state: LyricFxLineSurfaceState) {
        *self.state.lock() = state;
    }
}

impl CustomGpuSurface for LyricFxLineSurface {
    fn needs_backdrop(&self) -> bool {
        false
    }

    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut Window, bounds: gpui::Bounds<Pixels>, corners: gpui::Corners<Pixels>) {
        let state = self.state.lock().clone();
        let Some(b) = state.bitmap else { return; };
        let Some(mut image) = image::RgbaImage::from_raw(b.width, b.height, b.rgba_pixels.to_vec()) else { return; };
        if state.blur_px > 0. { image = image::imageops::fast_blur(&image, state.blur_px); }
        let fallback = static_line_mask_plan(b.width as f64, b.height as f64);
        let plan = state.karaoke_plan.as_ref().unwrap_or(&fallback);
        let offset = plan.mask_offset_at_ms(state.elapsed_ms);
        let (bright, dark) = twilight_gpu_fx::mask_alpha_for_scale(state.scale_percent);
        let columns: Vec<_> = (0..b.width).map(|x| {
            let pos = (x as f64 + 0.5) / b.width as f64 * plan.full_width_px;
            let mut t = ((pos - offset - plan.full_width_px) / plan.fade_width_px.max(0.001)).clamp(0., 1.);
            if plan.direction == LyricDirection::Rtl { t = 1. - t; }
            let t = (t * t * (3. - 2. * t)) as f32;
            let tint: [f32; 4] = std::array::from_fn(|i| state.sung_color[i] * (1. - t) + state.unsung_color[i] * t);
            let alpha = (bright as f32 * (1. - t) + dark as f32 * t) * tint[3];
            (tint, alpha, state.glow_alpha * (1. - t))
        }).collect();
        for row in image.rows_mut() {
            for (pixel, &(tint, alpha, glow)) in row.zip(&columns) {
                let a = pixel[3] as f32;
                for i in 0..3 {
                    pixel[i] = (pixel[i] as f32 * (1. - tint[3]) + 255. * tint[i] * tint[3]
                        + state.sung_color[i] * glow * a) as u8;
                }
                pixel[3] = (a * alpha) as u8;
                pixel.0.swap(0, 2);
            }
        }
        let texture = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(image)]));
        if let Err(error) = w.paint_image(bounds, bounds, corners, texture, 0, false) {
            tracing::warn!(%error, "lyric bitmap upload failed");
        }
    }

    #[cfg(windows)]
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        #[cfg(target_os = "windows")]
        {
            let state = self.state.lock().clone();
            let Some(bitmap) = state.bitmap else {
                return Ok(());
            };
            if bitmap.width == 0 || bitmap.height == 0 {
                return Ok(());
            }

            // SAFETY: Borrowed COM pointers supplied synchronously by DirectXRenderer.
            let device: ID3D11Device = unsafe { clone_borrowed_com_ptr(ctx.device) }
                .ok_or_else(|| anyhow::anyhow!("LyricFxLineSurface requires ID3D11Device"))?;
            // SAFETY: Valid borrowed ID3D11DeviceContext.
            let context: ID3D11DeviceContext = unsafe {
                clone_borrowed_com_ptr(ctx.device_context)
            }
            .ok_or_else(|| anyhow::anyhow!("LyricFxLineSurface requires ID3D11DeviceContext"))?;
            // SAFETY: Valid borrowed ID3D11RenderTargetView.
            let rtv: ID3D11RenderTargetView =
                unsafe { clone_borrowed_com_ptr(ctx.render_target_view) }
                    .ok_or_else(|| anyhow::anyhow!("LyricFxLineSurface requires active RTV"))?;

            let dev_addr = ctx.device as usize;
            let mut renderer_guard = self.renderer.lock();
            let mut dev_guard = self.cached_device.lock();
            if renderer_guard.is_none() || *dev_guard != dev_addr {
                *renderer_guard = Some(Dx11LyricFxRenderer::new(&device)?);
                *dev_guard = dev_addr;
            }
            let renderer = renderer_guard.as_mut().expect("lyric fx renderer ready");

            let word_srv: ID3D11ShaderResourceView = if state.blur_px > 0.01 {
                let blurred_tex = renderer.blur_lyric_line_rgba(
                    &context,
                    &bitmap.cache_key,
                    bitmap.width,
                    bitmap.height,
                    &bitmap.rgba_pixels,
                    state.blur_px,
                )?;
                let mut srv: Option<ID3D11ShaderResourceView> = None;
                // SAFETY: Valid `ID3D11Texture2D` returned from `blur_lyric_line_rgba`.
                unsafe { device.CreateShaderResourceView(&blurred_tex, None, Some(&mut srv))? };
                srv.ok_or_else(|| anyhow::anyhow!("missing SRV for blurred lyric texture"))?
            } else {
                let (_tex, srv) = twilight_gpu_fx::dx11::create_rgba_texture(
                    &device,
                    bitmap.width,
                    bitmap.height,
                    &bitmap.rgba_pixels,
                )?;
                srv
            };

            let fallback_plan = static_line_mask_plan(bitmap.width as f64, bitmap.height as f64);
            let plan = state.karaoke_plan.as_ref().unwrap_or(&fallback_plan);
            let rect_px = [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0.max(1.0),
                ctx.bounds.size.height.0.max(1.0),
            ];
            renderer.render_karaoke_word(
                &context,
                &rtv,
                &word_srv,
                ctx.viewport_width.max(1),
                ctx.viewport_height.max(1),
                rect_px,
                plan,
                state.elapsed_ms,
                state.scale_percent,
                state.sung_color,
                state.unsung_color,
                state.glow_alpha,
            )
        }
    }
}

fn static_line_mask_plan(width_px: f64, height_px: f64) -> KaraokeMaskPlan {
    let w = width_px.max(1.0);
    let h = height_px.max(1.0);
    let fade_w = h * DEFAULT_WORD_FADE_WIDTH;
    let width_ratio = fade_w / w;
    let total_aspect = 2.0 + width_ratio;
    let width_in_total = width_ratio / total_aspect;
    let left_pos = (1.0 - width_in_total) * 0.5;
    KaraokeMaskPlan {
        total_aspect,
        fade_width_px: fade_w,
        full_width_px: w,
        left_gradient_stop: left_pos,
        right_gradient_stop: left_pos + width_in_total,
        duration_ms: 1.0,
        direction: LyricDirection::Ltr,
        keyframes: vec![KaraokeMaskKeyframe {
            offset: 0.0,
            mask_offset_px: 0.0,
        }],
    }
}

#[cfg(target_os = "windows")]
unsafe fn clone_borrowed_com_ptr<I: windows_core::Interface>(raw: *mut c_void) -> Option<I> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: Caller supplies a live COM pointer valid for this synchronous DX11 draw hook.
    unsafe { I::from_raw_borrowed(&raw) }.cloned()
}

/// AMLL lyric line activity state governing typography weight, scale, blur, and opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricLineState {
    Singing,
    Presented,
    Past,
    #[default]
    Future,
}

/// GPUI AMLL lyric line element combining distance blur metrics, focus scale,
/// voice-role/duet alignment, optional translation line, and GPU shader surface mode.
#[derive(IntoElement)]
pub struct LyricFxLine {
    text: SharedString,
    translation: Option<SharedString>,
    romanized: Option<SharedString>,
    state: LyricLineState,
    voice_role: LyricVoiceRole,
    distance_from_active: usize,
    viewport_width_px: f64,
    blur_intensity: f64,
    scale_percent: Option<f64>,
    font_size: Pixels,
    gpu_surface: Option<Arc<LyricFxLineSurface>>,
    gpu_state: Option<LyricFxLineSurfaceState>,
    style: StyleRefinement,
}

impl LyricFxLine {
    /// Creates an AMLL lyric line element displaying `text`.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            translation: None,
            romanized: None,
            state: LyricLineState::Future,
            voice_role: LyricVoiceRole::Lead,
            distance_from_active: 0,
            viewport_width_px: 1280.0,
            blur_intensity: 1.0,
            scale_percent: None,
            font_size: px(32.0),
            gpu_surface: None,
            gpu_state: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn translation(mut self, translation: impl Into<Option<SharedString>>) -> Self {
        self.translation = translation.into();
        self
    }

    pub fn romanized(mut self, romanized: impl Into<Option<SharedString>>) -> Self {
        self.romanized = romanized.into();
        self
    }

    pub fn state(mut self, state: LyricLineState) -> Self {
        self.state = state;
        self
    }

    pub fn voice_role(mut self, role: LyricVoiceRole) -> Self {
        self.voice_role = role;
        self
    }

    pub fn distance(
        mut self,
        distance: usize,
        viewport_width_px: f64,
        blur_intensity: f64,
    ) -> Self {
        self.distance_from_active = distance;
        self.viewport_width_px = viewport_width_px;
        self.blur_intensity = blur_intensity;
        self
    }

    pub fn scale_percent(mut self, scale_percent: f64) -> Self {
        self.scale_percent = Some(scale_percent);
        self
    }

    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = size;
        self
    }

    /// Attaches a GPU [`LyricFxLineSurface`] & bitmap/karaoke state for DX11 blurred/swept text rendering.
    pub fn gpu_surface(
        mut self,
        surface: Arc<LyricFxLineSurface>,
        state: LyricFxLineSurfaceState,
    ) -> Self {
        self.gpu_surface = Some(surface);
        self.gpu_state = Some(state);
        self
    }

    /// Computes target distance blur (`px`) via `twilight_gpu_fx::blur_px_for_distance`.
    pub fn resolved_blur_px(&self) -> f64 {
        match self.state {
            LyricLineState::Singing | LyricLineState::Presented => 0.0,
            LyricLineState::Past | LyricLineState::Future => blur_px_for_distance(
                self.distance_from_active,
                self.viewport_width_px,
                self.blur_intensity,
            ),
        }
    }

    /// Computes effective scale percentage (`104%` active, `102%` presented, `75%` background, `100%` idle).
    pub fn resolved_scale_percent(&self) -> f64 {
        if let Some(s) = self.scale_percent {
            return s;
        }
        if self.voice_role == LyricVoiceRole::Background
            && !matches!(
                self.state,
                LyricLineState::Singing | LyricLineState::Presented
            )
        {
            return LYRIC_SCALE_BACKGROUND;
        }
        match self.state {
            LyricLineState::Singing => LYRIC_SCALE_ACTIVE,
            LyricLineState::Presented => LYRIC_SCALE_PRESENTED,
            LyricLineState::Past | LyricLineState::Future => LYRIC_SCALE_INACTIVE,
        }
    }
}

impl Styled for LyricFxLine {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for LyricFxLine {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let active_color = theme
            .map(|t| t.tokens.color("playback.lyrics.activeText"))
            .unwrap_or_else(Hsla::white);
        let inactive_color = theme
            .map(|t| t.tokens.color("playback.lyrics.text"))
            .unwrap_or_else(|| Hsla::white().opacity(0.42));
        let translation_color = theme
            .map(|t| t.tokens.color("playback.lyrics.translation"))
            .unwrap_or_else(|| Hsla::white().opacity(0.62));

        let scale_ratio = (self.resolved_scale_percent() / 100.0) as f32;
        let blur_px = self.resolved_blur_px() as f32;

        let line_opacity = match self.state {
            LyricLineState::Singing => LYRIC_OPACITY_SINGING as f32,
            LyricLineState::Presented => LYRIC_OPACITY_PRESENTED as f32,
            LyricLineState::Past => LYRIC_OPACITY_PAST as f32,
            LyricLineState::Future => LYRIC_OPACITY_FUTURE as f32,
        };
        let blur_dim = (1.0 - (blur_px / 4.0) * 0.25).clamp(0.45, 1.0);

        let text_color = match self.state {
            LyricLineState::Singing => active_color.opacity(line_opacity),
            LyricLineState::Presented => active_color.opacity(line_opacity),
            LyricLineState::Past | LyricLineState::Future => {
                inactive_color.opacity((line_opacity * blur_dim).clamp(0.15, 1.0))
            }
        };

        let mut wrapper = div().flex().flex_col().gap(px(4.0));
        *wrapper.style() = self.style;
        wrapper = wrapper.flex().flex_col().gap(px(4.0));

        if self.voice_role == LyricVoiceRole::Harmony {
            wrapper = wrapper.items_end().text_right();
        } else {
            wrapper = wrapper.items_start().text_left();
        }

        if let (Some(gpu_surf), Some(mut gpu_st)) = (self.gpu_surface, self.gpu_state) {
            gpu_st.blur_px = blur_px;
            gpu_surf.update_state(gpu_st);
            let h = px((f32::from(self.font_size) * scale_ratio * 1.3).max(20.0));
            let dyn_surf: Arc<dyn CustomGpuSurface> = gpu_surf;
            return wrapper.child(surface(dyn_surf).w_full().h(h));
        }

        let main_font_px_val = (f32::from(self.font_size) * scale_ratio).max(12.0);
        let main_font_px = px(main_font_px_val);
        wrapper = wrapper.child(
            div()
                .text_size(main_font_px)
                .font_weight(match self.state {
                    LyricLineState::Singing | LyricLineState::Presented => gpui::FontWeight::BOLD,
                    _ => gpui::FontWeight::SEMIBOLD,
                })
                .text_color(text_color)
                .child(self.text),
        );

        if let Some(sub) = self.translation.filter(|s| !s.is_empty()) {
            let sub_alpha = (line_opacity * 0.85 * blur_dim).clamp(0.15, 1.0);
            wrapper = wrapper.child(
                div()
                    .text_size(px((main_font_px_val * 0.56).max(12.0)))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(translation_color.opacity(sub_alpha))
                    .child(sub),
            );
        }

        if let Some(rom) = self.romanized.filter(|s| !s.is_empty()) {
            let rom_alpha = (line_opacity * 0.7 * blur_dim).clamp(0.12, 1.0);
            wrapper = wrapper.child(
                div()
                    .text_size(px((main_font_px_val * 0.48).max(11.0)))
                    .text_color(translation_color.opacity(rom_alpha))
                    .child(rom),
            );
        }

        wrapper
    }
}

/// GPU NV12/RGBA MV backdrop & video viewport element wrapping [`MvVideoSurface`].
#[derive(IntoElement)]
pub struct MvVideoView {
    surface: Arc<MvVideoSurface>,
    pending_frame: Option<(Option<MvDecodedPixels>, MvDisplayMode, bool)>,
    object_fit: ObjectFit,
    corner_radius: Pixels,
    style: StyleRefinement,
}

impl MvVideoView {
    /// Creates an MV video surface view backed by `surface`.
    pub fn new(surface: Arc<MvVideoSurface>) -> Self {
        Self {
            surface,
            pending_frame: None,
            object_fit: ObjectFit::Cover,
            corner_radius: px(0.0),
            style: StyleRefinement::default(),
        }
    }

    /// Uploads a new decoded NV12/RGBA video frame and updates mode & scrim tone before painting.
    pub fn with_frame(
        mut self,
        frame: Option<MvDecodedPixels>,
        mode: MvDisplayMode,
        dark_text_tone: bool,
    ) -> Self {
        self.pending_frame = Some((frame, mode, dark_text_tone));
        self
    }

    pub fn object_fit(mut self, fit: ObjectFit) -> Self {
        self.object_fit = fit;
        self
    }

    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.corner_radius = radius;
        self
    }
}

impl Styled for MvVideoView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MvVideoView {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if let Some((frame, mode, dark_tone)) = self.pending_frame {
            self.surface.set_frame(frame, mode, dark_tone);
        }

        let mut container = div().relative().overflow_hidden();
        *container.style() = self.style;
        if self.corner_radius > px(0.0) {
            container = container.rounded(self.corner_radius);
        }

        let dyn_surface: Arc<dyn CustomGpuSurface> = self.surface;
        container.child(
            surface(dyn_surface)
                .size_full()
                .object_fit(self.object_fit)
                .rounded(self.corner_radius),
        )
    }
}

/// Convenience helper producing a fallback [`MasteredFluidCover`] from theme accent & tone.
pub fn fallback_fluid_cover_for_theme(theme: &ActiveThemeState) -> MasteredFluidCover {
    let hex = theme
        .runtime
        .tokens
        .get("color.primary.500")
        .map(String::as_str)
        .unwrap_or("#2563eb");
    twilight_gpu_fx::create_fallback_fluid_cover(hex, theme.material_tone())
}
