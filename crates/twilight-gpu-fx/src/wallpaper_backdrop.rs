//! Direct3D 11 GPU wallpaper renderer supporting `AppBackgroundEffect`
//! (`blur` 0..30px, `dim` 0..80%, `brightness` 50..120%, `scale` 1..3x, `position_x/y` 0..100%).

#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, UploadedTexture, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer,
};
#[cfg(windows)]
use crate::lyric_fx::LyricBlurCBuffer;
#[cfg(windows)]
use anyhow::{Context, Result};
#[cfg(windows)]
use bytemuck::{Pod, Zeroable};
#[cfg(windows)]
use gpui::{ContentMask, CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D11::{
            ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
            ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
        },
        Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM},
    },
};

/// Decoded RGBA8 wallpaper bitmap uploaded lazily to D3D11.
#[derive(Debug, Clone)]
pub struct WallpaperImageBitmap {
    pub cache_key: String,
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Arc<[u8]>,
}

/// Effect parameters matching `AppBackgroundEffect` (`twilight-theme`).
#[derive(Debug, Clone)]
pub struct WallpaperBackdropParams {
    pub image: Option<WallpaperImageBitmap>,
    /// Gaussian blur in logical pixels (`0.0..=30.0`).
    pub blur_px: f32,
    /// Brightness multiplier (`0.5..=1.2`, where `1.0 == 100%`).
    pub brightness: f32,
    /// Dimming fraction (`0.0..=0.8`, where `0.8 == 80%`).
    pub dim: f32,
    /// Zoom scale (`1.0..=3.0`).
    pub scale: f32,
    /// Normalized horizontal focal position (`0.0..=1.0`, `0.5 == 50%`).
    pub position_x: f32,
    /// Normalized vertical focal position (`0.0..=1.0`, `0.5 == 50%`).
    pub position_y: f32,
    /// Corner radius in logical pixels.
    pub corner_radius_px: f32,
    /// Output opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Solid fallback background RGBA (`0.0..=1.0`) beneath semi-transparent wallpapers.
    pub fallback_rgba: [f32; 4],
}

impl Default for WallpaperBackdropParams {
    fn default() -> Self {
        Self {
            image: None,
            blur_px: 0.0,
            brightness: 1.0,
            dim: 0.0,
            scale: 1.0,
            position_x: 0.5,
            position_y: 0.5,
            corner_radius_px: 0.0,
            opacity: 1.0,
            fallback_rgba: [0.09, 0.094, 0.102, 1.0],
        }
    }
}

impl WallpaperBackdropParams {
    /// Clamps parameters to `AppBackgroundEffect` domain bounds.
    pub fn clamped(&self) -> Self {
        Self {
            image: self.image.clone(),
            blur_px: if self.blur_px.is_finite() {
                self.blur_px.clamp(0.0, 30.0)
            } else {
                0.0
            },
            brightness: if self.brightness.is_finite() {
                self.brightness.clamp(0.5, 1.2)
            } else {
                1.0
            },
            dim: if self.dim.is_finite() {
                self.dim.clamp(0.0, 0.8)
            } else {
                0.0
            },
            scale: if self.scale.is_finite() {
                self.scale.clamp(1.0, 3.0)
            } else {
                1.0
            },
            position_x: if self.position_x.is_finite() {
                self.position_x.clamp(0.0, 1.0)
            } else {
                0.5
            },
            position_y: if self.position_y.is_finite() {
                self.position_y.clamp(0.0, 1.0)
            } else {
                0.5
            },
            corner_radius_px: if self.corner_radius_px.is_finite() {
                self.corner_radius_px.max(0.0)
            } else {
                0.0
            },
            opacity: if self.opacity.is_finite() {
                self.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            fallback_rgba: self.fallback_rgba,
        }
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WallpaperCBuffer {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    viewport_and_img: [f32; 4],
    effect_params: [f32; 4],
    pos_and_opacity: [f32; 4],
    fallback_rgba: [f32; 4],
}

/// Shared DX11 renderer cache persisted across frames via `window.use_keyed_state`.
#[cfg(windows)]
#[derive(Clone, Debug, Default)]
pub struct WallpaperBackdropCache(Arc<Mutex<Option<Dx11WallpaperBackdropRenderer>>>);

#[cfg(not(windows))]
#[derive(Clone, Debug, Default)]
pub struct WallpaperBackdropCache(Arc<Mutex<Option<(String, Arc<gpui::RenderImage>)>>>);

/// DX11 multi-pass (2-pass separable Gaussian blur + cover/zoom/brightness/dim composite) renderer.
#[cfg(windows)]
#[derive(Debug)]
pub struct Dx11WallpaperBackdropRenderer {
    device: ID3D11Device,
    fullscreen_vs: ID3D11VertexShader,
    blur_ps: ID3D11PixelShader,
    blur_cb: ID3D11Buffer,
    quad_vs: ID3D11VertexShader,
    present_ps: ID3D11PixelShader,
    present_cb: ID3D11Buffer,
    common: CommonPipelineObjects,
    uploaded_key: String,
    uploaded_tex: Option<UploadedTexture>,
    blur_ping: Option<OffscreenTarget>,
    blur_pong: Option<OffscreenTarget>,
    cached_blur_key: String,
    cached_blur_px: f32,
    test_output: Option<OffscreenTarget>,
}

#[cfg(windows)]
impl Dx11WallpaperBackdropRenderer {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            fullscreen_vs: create_vertex_shader(device, compiled_shaders::LYRIC_FULLSCREEN_VS)?,
            blur_ps: create_pixel_shader(device, compiled_shaders::LYRIC_BLUR_PS)?,
            blur_cb: create_constant_buffer::<LyricBlurCBuffer>(device)?,
            quad_vs: create_vertex_shader(device, compiled_shaders::WALLPAPER_QUAD_VS)?,
            present_ps: create_pixel_shader(device, compiled_shaders::WALLPAPER_BACKDROP_PS)?,
            present_cb: create_constant_buffer::<WallpaperCBuffer>(device)?,
            common: CommonPipelineObjects::new(device)?,
            uploaded_key: String::new(),
            uploaded_tex: None,
            blur_ping: None,
            blur_pong: None,
            cached_blur_key: String::new(),
            cached_blur_px: -1.0,
            test_output: None,
        })
    }

    fn ensure_wallpaper_srv(
        &mut self,
        context: &ID3D11DeviceContext,
        bmp: &WallpaperImageBitmap,
        blur_px: f32,
    ) -> Result<(ID3D11ShaderResourceView, u32, u32)> {
        let needed_bytes = (bmp.width as usize)
            .saturating_mul(bmp.height as usize)
            .saturating_mul(4);
        anyhow::ensure!(
            bmp.width > 0 && bmp.height > 0 && bmp.rgba_pixels.len() >= needed_bytes,
            "invalid wallpaper RGBA buffer"
        );
        if self.uploaded_key != bmp.cache_key || self.uploaded_tex.is_none() {
            self.uploaded_tex = None;
            UploadedTexture::upload(
                &mut self.uploaded_tex,
                &self.device,
                context,
                bmp.width,
                bmp.height,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                &bmp.rgba_pixels[..needed_bytes],
                bmp.width * 4,
            )?;
            self.uploaded_key = bmp.cache_key.clone();
            self.cached_blur_key.clear();
        }
        let sharp_srv = self
            .uploaded_tex
            .as_ref()
            .context("missing uploaded wallpaper SRV")?
            .srv
            .clone();

        if blur_px <= 0.05 {
            return Ok((sharp_srv, bmp.width, bmp.height));
        }

        // Downsample blurred target for large wallpapers so Gaussian blur stays fast and smooth.
        let max_blur_dim = 960u32;
        let (bw, bh) = if bmp.width > max_blur_dim || bmp.height > max_blur_dim {
            let scale = (max_blur_dim as f32 / bmp.width.max(bmp.height) as f32).min(1.0);
            (
                ((bmp.width as f32 * scale).round() as u32).max(1),
                ((bmp.height as f32 * scale).round() as u32).max(1),
            )
        } else {
            (bmp.width, bmp.height)
        };
        let blur_sigma = (blur_px * (bw as f32 / bmp.width.max(1) as f32)).max(0.25);

        let needs_reblur = self.cached_blur_key != bmp.cache_key
            || (self.cached_blur_px - blur_px).abs() > 0.05
            || self
                .blur_pong
                .as_ref()
                .is_none_or(|t| t.width != bw || t.height != bh);

        if needs_reblur {
            let ping = OffscreenTarget::ensure(
                &mut self.blur_ping,
                &self.device,
                bw,
                bh,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            )?
            .clone();
            let pong = OffscreenTarget::ensure(
                &mut self.blur_pong,
                &self.device,
                bw,
                bh,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            )?
            .clone();

            let radius_px = 3.0 * blur_sigma;
            let h_cb = LyricBlurCBuffer {
                texel_step: [1.0 / bw as f32, 0.0],
                sigma: blur_sigma,
                radius_px,
            };
            update_constant_buffer(context, &self.blur_cb, &h_cb)?;
            unbind_ps_srvs(context);
            draw_quad_pass(
                context,
                &self.fullscreen_vs,
                &self.blur_ps,
                &self.blur_cb,
                &[Some(sharp_srv)],
                &self.common.linear_clamp_sampler,
                &ping.rtv,
                bw,
                bh,
                &self.common.blend_opaque,
                &self.common.depth_disabled,
                &self.common.rasterizer_none,
                None,
            );

            let v_cb = LyricBlurCBuffer {
                texel_step: [0.0, 1.0 / bh as f32],
                sigma: blur_sigma,
                radius_px,
            };
            update_constant_buffer(context, &self.blur_cb, &v_cb)?;
            unbind_ps_srvs(context);
            draw_quad_pass(
                context,
                &self.fullscreen_vs,
                &self.blur_ps,
                &self.blur_cb,
                &[Some(ping.srv)],
                &self.common.linear_clamp_sampler,
                &pong.rtv,
                bw,
                bh,
                &self.common.blend_opaque,
                &self.common.depth_disabled,
                &self.common.rasterizer_none,
                None,
            );

            self.cached_blur_key = bmp.cache_key.clone();
            self.cached_blur_px = blur_px;
        }

        let blurred_srv = self
            .blur_pong
            .as_ref()
            .context("missing blurred wallpaper SRV")?
            .srv
            .clone();
        Ok((blurred_srv, bmp.width, bmp.height))
    }

    pub fn composite_to_rtv(
        &mut self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        ctx: &Dx11SurfaceContext,
        params: &WallpaperBackdropParams,
        scale_factor: f32,
        scissor: RECT,
    ) -> Result<()> {
        let params = params.clamped();
        let Some(ref bmp) = params.image else {
            return Ok(());
        };
        let blur_phys = params.blur_px * scale_factor.max(1.0);
        let (srv, img_w, img_h) = self.ensure_wallpaper_srv(context, bmp, blur_phys)?;

        let cb = WallpaperCBuffer {
            rect_px: [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0.max(1.0),
                ctx.bounds.size.height.0.max(1.0),
            ],
            clip_px: [
                ctx.content_mask.bounds.origin.x.0,
                ctx.content_mask.bounds.origin.y.0,
                ctx.content_mask.bounds.size.width.0,
                ctx.content_mask.bounds.size.height.0,
            ],
            viewport_and_img: [
                ctx.viewport_width.max(1) as f32,
                ctx.viewport_height.max(1) as f32,
                img_w as f32,
                img_h as f32,
            ],
            effect_params: [
                params.brightness,
                params.dim,
                params.scale,
                params.corner_radius_px * scale_factor.max(1.0),
            ],
            pos_and_opacity: [params.position_x, params.position_y, params.opacity, 0.0],
            fallback_rgba: params.fallback_rgba,
        };
        update_constant_buffer(context, &self.present_cb, &cb)?;
        unbind_ps_srvs(context);

        draw_quad_pass(
            context,
            &self.quad_vs,
            &self.present_ps,
            &self.present_cb,
            &[Some(srv)],
            &self.common.linear_clamp_sampler,
            target_rtv,
            ctx.viewport_width.max(1),
            ctx.viewport_height.max(1),
            &self.common.blend_alpha,
            &self.common.depth_disabled,
            &self.common.rasterizer_scissor,
            Some(scissor),
        );
        Ok(())
    }

    /// Headless render-to-texture helper used for automated DX11 GPU verification tests.
    pub fn render_to_offscreen(
        &mut self,
        context: &ID3D11DeviceContext,
        ctx: &Dx11SurfaceContext,
        params: &WallpaperBackdropParams,
    ) -> Result<ID3D11Texture2D> {
        let dst = OffscreenTarget::ensure(
            &mut self.test_output,
            &self.device,
            ctx.viewport_width.max(1),
            ctx.viewport_height.max(1),
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let clear = [0.0f32, 0.0, 0.0, 0.0];
        // SAFETY: Valid RTV created on `self.device`.
        unsafe { context.ClearRenderTargetView(&dst.rtv, &clear) };
        let scissor = RECT {
            left: 0,
            top: 0,
            right: ctx.viewport_width.max(1) as i32,
            bottom: ctx.viewport_height.max(1) as i32,
        };
        self.composite_to_rtv(context, &dst.rtv, ctx, params, 1.0, scissor)?;
        Ok(dst.texture)
    }
}

/// GPUI [`CustomGpuSurface`] rendering wallpaper images with `AppBackgroundEffect`.
#[derive(Debug)]
pub struct WallpaperBackdropSurface {
    params: Mutex<WallpaperBackdropParams>,
    scale_factor: f32,
    cache: WallpaperBackdropCache,
}

impl WallpaperBackdropSurface {
    pub fn new(
        params: WallpaperBackdropParams,
        scale_factor: f32,
        cache: WallpaperBackdropCache,
    ) -> Self {
        Self {
            params: Mutex::new(params),
            scale_factor,
            cache,
        }
    }

    pub fn update_params(&self, params: WallpaperBackdropParams) {
        *self.params.lock() = params;
    }
}

#[cfg(not(windows))]
impl gpui::CustomGpuSurface for WallpaperBackdropSurface {
    fn paint_gpui(&self, w: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        use gpui::{Bounds, RenderImage, Rgba, fill, point, size};
        let p = self.params.lock().clamped();
        let [r, g, b, a] = p.fallback_rgba;
        w.paint_quad(fill(bounds, Rgba { r, g, b, a: a * p.opacity }).corner_radii(corners));
        let Some(img) = p.image else { return; };
        if img.width == 0 || img.height == 0 { return; }
        let sigma = p.blur_px * self.scale_factor;
        let key = format!("{}:{}:{}:{sigma}:{}:{}", img.cache_key, img.width, img.height, p.brightness, p.dim);
        let mut cache = self.cache.0.lock();
        if cache.as_ref().is_none_or(|(last, _)| last != &key) {
            let Some(mut rgba) = image::RgbaImage::from_raw(img.width, img.height, img.rgba_pixels.to_vec()) else { return; };
            if sigma > 0. { rgba = image::imageops::fast_blur(&rgba, sigma); }
            for pixel in rgba.pixels_mut() {
                for c in &mut pixel.0[..3] { *c = (f32::from(*c) * p.brightness * (1. - p.dim)) as u8; }
                pixel.0.swap(0, 2);
            }
            *cache = Some((key, Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))));
        }
        let scale = (bounds.size.width / img.width as f32).max(bounds.size.height / img.height as f32) * p.scale;
        let dims = size(scale * img.width as f32, scale * img.height as f32);
        let origin = bounds.origin + point((bounds.size.width - dims.width) * p.position_x, (bounds.size.height - dims.height) * p.position_y);
        let texture = cache.as_ref().unwrap().1.clone();
        w.with_element_opacity(Some(p.opacity), |w| {
            if let Err(error) = w.paint_image(bounds, Bounds::new(origin, dims), corners, texture, 0, false) {
                tracing::warn!(%error, "wallpaper upload failed");
            }
        });
    }
}

#[cfg(windows)]
impl CustomGpuSurface for WallpaperBackdropSurface {
    fn needs_backdrop(&self) -> bool {
        false
    }

    fn is_optional(&self) -> bool {
        true
    }

    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let w = ctx.viewport_width;
        let h = ctx.viewport_height;
        let clip = content_mask_to_scissor(
            &ContentMask {
                bounds: ctx.bounds.intersect(&ctx.content_mask.bounds),
            },
            w,
            h,
        );
        if clip.left >= clip.right || clip.top >= clip.bottom {
            return Ok(());
        }
        let params = self.params.lock().clone();
        if params.image.is_none() || params.opacity <= 0.001 {
            return Ok(());
        }

        // SAFETY: GPUI lends these COM interfaces for this synchronous draw call.
        let (device, context, target) = unsafe {
            (
                clone_borrowed_com::<ID3D11Device>(ctx.device)
                    .context("missing wallpaper device")?,
                clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context)
                    .context("missing wallpaper context")?,
                clone_borrowed_com::<ID3D11RenderTargetView>(ctx.render_target_view)
                    .context("missing wallpaper target")?,
            )
        };
        let mut slot = self.cache.0.lock();
        if slot
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device))
        {
            *slot = Some(Dx11WallpaperBackdropRenderer::new(&device)?);
        }
        slot.as_mut()
            .expect("wallpaper renderer ready")
            .composite_to_rtv(&context, &target, ctx, &params, self.scale_factor, clip)
    }
}
