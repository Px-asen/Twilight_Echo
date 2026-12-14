//! Neutral Gaussian blur of the live GPUI scene below an element.
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, update_constant_buffer,
};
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

/// Keeps shaders and resizable scratch textures across frames, never the captured backdrop.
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
        let [x, y, width, height] = [
            ctx.bounds.origin.x.0,
            ctx.bounds.origin.y.0,
            ctx.bounds.size.width.0,
            ctx.bounds.size.height.0,
        ];
        // Extend interior pixel centres on the first read, before any reduction can
        // mix a neighbouring row into an isolated element.
        let limits = if self.clamp_to_bounds {
            let left = x.ceil() + 0.5;
            let top = y.ceil() + 0.5;
            [
                left / w as f32,
                top / h as f32,
                ((x + width).floor() - 0.5).max(left) / w as f32,
                ((y + height).floor() - 0.5).max(top) / h as f32,
            ]
        } else {
            FULL_UV
        };
        slot.as_mut().unwrap().draw(
            &context,
            source,
            target,
            (w, h),
            clip,
            self.sigma_px,
            FilterParams {
                uv_step: [1. / w as f32, 1. / h as f32],
                axis: [0.; 2],
                rect: [x, y, width, height],
                style: [self.radius_px, self.saturation, 1., 0.],
                limits,
                pairs: [[0.; 2]; 6],
            },
        )
    }
}

const FULL_UV: [f32; 4] = [0., 0., 1., 1.];
// Six bilinear pairs on either side cover every texel out to 3 sigma.
const MAX_SIGMA: f32 = 4.;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FilterParams {
    uv_step: [f32; 2],
    axis: [f32; 2],
    rect: [f32; 4],
    style: [f32; 4],
    limits: [f32; 4],
    pairs: [[f32; 2]; 6],
}

impl FilterParams {
    fn set_gaussian(&mut self, sigma: f32) {
        let weight = |x: f32| (-0.5 * (x / sigma).powi(2)).exp();
        let mut sum = 1.;
        for (i, pair) in self.pairs.iter_mut().enumerate() {
            // One linear sample at the weighted centroid exactly combines two
            // adjacent texels, leaving no gaps between taps at large radii.
            let x = (2 * i + 1) as f32;
            let b = weight(x + 1.);
            let total = weight(x) + b;
            *pair = [x + b / total.max(f32::MIN_POSITIVE), total];
            sum += 2. * total;
        }
        self.style[2] = 1. / sum;
        for pair in &mut self.pairs {
            pair[1] /= sum;
        }
    }
}

#[derive(Debug)]
struct BlurRenderer {
    device: ID3D11Device,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    output_ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    common: CommonPipelineObjects,
    reductions: Vec<Option<OffscreenTarget>>,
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
            reductions: Vec::new(),
            ping: None,
        })
    }
    fn draw(
        &mut self,
        context: &ID3D11DeviceContext,
        mut source: ID3D11ShaderResourceView,
        target: ID3D11RenderTargetView,
        (w, h): (u32, u32),
        clip: RECT,
        sigma: f32,
        mut params: FilterParams,
    ) -> Result<()> {
        let pass = |input: ID3D11ShaderResourceView,
                    output: &ID3D11RenderTargetView,
                    size: (u32, u32),
                    scissor: Option<RECT>,
                    params: &FilterParams|
         -> Result<()> {
            update_constant_buffer(context, &self.cb, params)?;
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
            Ok(())
        };
        if sigma <= 0. {
            return pass(source, &target, (w, h), Some(clip), &params);
        }

        // Each reduction averages an aligned 2x2 block. Rounding the allocation up
        // and keeping the stride exact avoids phase drift on odd-sized windows.
        let (mut sw, mut sh) = (w, h);
        let mut scale = 1.;
        let mut levels = 0;
        while sigma > MAX_SIGMA * scale && (sw > 1 || sh > 1) {
            params.uv_step = [2. / sw as f32, 2. / sh as f32];
            (sw, sh) = (sw.div_ceil(2), sh.div_ceil(2));
            if self.reductions.len() == levels {
                self.reductions.push(None);
            }
            let dst = OffscreenTarget::ensure(
                &mut self.reductions[levels],
                &self.device,
                sw,
                sh,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            )?;
            pass(source, &dst.rtv, (sw, sh), None, &params)?;
            source = dst.srv.clone();
            params.limits = FULL_UV;
            scale *= 2.;
            levels += 1;
        }
        let ping = OffscreenTarget::ensure(
            &mut self.ping,
            &self.device,
            sw,
            sh,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?;
        // Subtract the variance contributed by the box reduction and bilinear enlargement.
        params.set_gaussian((sigma * sigma - (scale * scale - 1.) * 0.25).sqrt() / scale);
        params.uv_step = [1. / sw as f32, 1. / sh as f32];
        params.axis = [params.uv_step[0], 0.];
        pass(source, &ping.rtv, (sw, sh), None, &params)?;
        params.limits = FULL_UV;
        params.axis = [0., params.uv_step[1]];
        if levels == 0 {
            return pass(ping.srv.clone(), &target, (w, h), Some(clip), &params);
        }

        // Reuse the last reduction for the vertical pass. Only the inexpensive
        // composite runs at full resolution, clipped to the visible glass.
        let blurred = self.reductions[levels - 1].as_ref().unwrap();
        pass(ping.srv.clone(), &blurred.rtv, (sw, sh), None, &params)?;
        params.uv_step = params.uv_step.map(|step| step / scale);
        params.style[2] = 1.;
        pass(blurred.srv.clone(), &target, (w, h), Some(clip), &params)
    }
}
