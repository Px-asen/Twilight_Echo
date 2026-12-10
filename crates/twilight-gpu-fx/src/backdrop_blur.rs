//! Neutral Gaussian blur of the live GPUI scene below an element.
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, update_constant_buffer,
};
use crate::lyric_fx::LyricBlurCBuffer;
use anyhow::{Context, Result};
use gpui::{ContentMask, CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D11::{
            ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
            ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11VertexShader,
        },
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
};

/// Keeps shaders and a resizable scratch texture across frames, never the captured backdrop.
#[derive(Clone, Debug, Default)]
pub struct BackdropBlurCache(Arc<Mutex<Option<BlurRenderer>>>);

/// A decorative backdrop effect; clipping applies only to output, not to neighbouring samples.
#[derive(Debug)]
pub struct BackdropBlurSurface {
    sigma_px: f32,
    radius_px: f32,
    saturation: f32,
    clamp_to_bounds: bool,
    cache: BackdropBlurCache,
}

impl BackdropBlurSurface {
    /// Gaussian standard deviation in physical pixels (CSS blur length × display scale).
    pub fn new(sigma_px: f32, cache: BackdropBlurCache) -> Self {
        Self {
            sigma_px,
            cache,
            radius_px: 0.,
            saturation: 1.,
            clamp_to_bounds: false,
        }
    }
    /// Rounded clipping and CSS saturation for a translucent control.
    pub fn rounded_filter(mut self, radius_px: f32, saturation: f32) -> Self {
        self.radius_px = radius_px;
        self.saturation = saturation;
        self
    }
    pub fn clamp_to_bounds(mut self, enabled: bool) -> Self {
        self.clamp_to_bounds = enabled;
        self
    }
}

impl CustomGpuSurface for BackdropBlurSurface {
    fn needs_backdrop(&self) -> bool {
        true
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
        if clip.left >= clip.right
            || clip.top >= clip.bottom
            || (self.sigma_px <= 0.0 && self.saturation == 1.)
        {
            return Ok(());
        }
        // SAFETY: GPUI lends these COM interfaces for this draw only.
        let (device, context, target, source) = unsafe {
            (
                clone_borrowed_com::<ID3D11Device>(ctx.device).context("missing blur device")?,
                clone_borrowed_com(ctx.device_context).context("missing blur context")?,
                clone_borrowed_com(ctx.render_target_view).context("missing blur target")?,
                clone_borrowed_com(ctx.backdrop_srv).context("missing scene snapshot")?,
            )
        };
        let mut slot = self.cache.0.lock();
        if slot
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device))
        {
            *slot = Some(BlurRenderer::new(&device)?);
        }
        slot.as_mut().unwrap().draw(
            &context,
            source,
            target,
            (w, h),
            clip,
            FilterParams {
                kernel: LyricBlurCBuffer {
                    texel_step: [0.; 2],
                    sigma: self.sigma_px,
                    radius_px: 3. * self.sigma_px,
                },
                rect: [
                    ctx.bounds.origin.x.0,
                    ctx.bounds.origin.y.0,
                    ctx.bounds.size.width.0,
                    ctx.bounds.size.height.0,
                ],
                style: [self.radius_px, self.saturation, if self.clamp_to_bounds { 1. } else { 0. }, 0.],
                viewport: [w as f32, h as f32, 0., 0.],
            },
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FilterParams {
    kernel: LyricBlurCBuffer,
    rect: [f32; 4],
    style: [f32; 4],
    viewport: [f32; 4],
}
#[derive(Debug)]
struct BlurRenderer {
    device: ID3D11Device,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    output_ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    common: CommonPipelineObjects,
    ping: Option<OffscreenTarget>,
}
impl BlurRenderer {
    fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            vs: create_vertex_shader(device, compiled_shaders::LYRIC_FULLSCREEN_VS)?,
            ps: create_pixel_shader(device, compiled_shaders::BACKDROP_BLUR_PS)?,
            output_ps: create_pixel_shader(device, compiled_shaders::BACKDROP_FILTER_PS)?,
            cb: create_constant_buffer::<FilterParams>(device)?,
            common: CommonPipelineObjects::new(device)?,
            ping: None,
        })
    }
    fn draw(
        &mut self,
        context: &ID3D11DeviceContext,
        source: ID3D11ShaderResourceView,
        target: ID3D11RenderTargetView,
        (w, h): (u32, u32),
        clip: RECT,
        mut params: FilterParams,
    ) -> Result<()> {
        let sigma = params.kernel.sigma;
        // Half-resolution intermediate for larger kernels: linear sampling also integrates
        // subpixel details that the 13 taps would otherwise skip on high-contrast text.
        let (sw, sh) = if sigma >= 4.0 {
            (w.div_ceil(2), h.div_ceil(2))
        } else {
            (w, h)
        };
        let ping = OffscreenTarget::ensure(
            &mut self.ping,
            &self.device,
            sw,
            sh,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?;
        for (texel_step, input, output, size, scissor) in [
            ([1.0 / w as f32, 0.0], source, &ping.rtv, (sw, sh), None),
            (
                [0.0, 1.0 / h as f32],
                ping.srv.clone(),
                &target,
                (w, h),
                Some(clip),
            ),
        ] {
            params.kernel.texel_step = texel_step;
            update_constant_buffer(context, &self.cb, &params)?;
            draw_quad_pass(
                context,
                &self.vs,
                if scissor.is_some() {
                    &self.output_ps
                } else {
                    &self.ps
                },
                &self.cb,
                &[Some(input)],
                &self.common.linear_clamp_sampler,
                output,
                size.0,
                size.1,
                &self.common.blend_opaque,
                &self.common.depth_disabled,
                if scissor.is_some() {
                    &self.common.rasterizer_scissor
                } else {
                    &self.common.rasterizer_none
                },
                scissor,
            );
        }
        Ok(())
    }
}
