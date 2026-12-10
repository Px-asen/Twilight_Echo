//! A single temporary compositor draw for the cover/instrument handoff.
//! All type, artwork and orbit layers scale about one shared origin.
use crate::dx11::{self, CommonPipelineObjects};
use anyhow::{Context, Result};
use gpui::{ContentMask, CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11VertexShader,
};
#[derive(Debug)]
struct Program {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
}
#[derive(Default, Clone, Debug)]
pub struct HandoffCache(Arc<Mutex<Option<Program>>>);
#[derive(Debug)]
pub struct HandoffSurface {
    pub cache: HandoffCache,
    pub zoom: f32,
    pub offset_px: f32,
    pub opacity: f32,
    pub background: u32,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    region: [f32; 4],
    effect: [f32; 4],
    paper: [f32; 4],
    viewport: [f32; 4],
}
impl CustomGpuSurface for HandoffSurface {
    fn needs_backdrop(&self) -> bool {
        true
    }
    fn is_optional(&self) -> bool {
        true
    }
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let (w, h) = (ctx.viewport_width, ctx.viewport_height);
        let clip = dx11::content_mask_to_scissor(
            &ContentMask {
                bounds: ctx.bounds.intersect(&ctx.content_mask.bounds),
            },
            w,
            h,
        );
        if clip.left >= clip.right || clip.top >= clip.bottom {
            return Ok(());
        }
        // GPUI owns these interfaces; clones are retained only for this draw (the
        // program cache is keyed by the rendering device, not a viewport texture).
        let (device, context, target, source) = unsafe {
            (
                dx11::clone_borrowed_com::<ID3D11Device>(ctx.device).context("handoff device")?,
                dx11::clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context)
                    .context("handoff context")?,
                dx11::clone_borrowed_com(ctx.render_target_view).context("handoff target")?,
                dx11::clone_borrowed_com(ctx.backdrop_srv).context("handoff scene")?,
            )
        };
        let mut cache = self.cache.0.lock();
        if cache
            .as_ref()
            .is_none_or(|p| !dx11::same_com_device(&p.device, ctx.device))
        {
            *cache = Some(Program {
                device: device.clone(),
                common: CommonPipelineObjects::new(&device)?,
                vs: dx11::create_vertex_shader(
                    &device,
                    dx11::compiled_shaders::LYRIC_FULLSCREEN_VS,
                )?,
                ps: dx11::create_pixel_shader(&device, dx11::compiled_shaders::STAGE_HANDOFF_PS)?,
                cb: dx11::create_constant_buffer::<Params>(&device)?,
            });
        }
        let p = cache.as_ref().unwrap();
        let b = ctx.bounds;
        let channel = |n: u32| ((self.background >> n) & 255) as f32 / 255.;
        let params = Params {
            region: [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0],
            effect: [self.zoom, self.offset_px, self.opacity, 0.],
            paper: [channel(16), channel(8), channel(0), 1.],
            viewport: [1. / w as f32, 1. / h as f32, 0., 0.],
        };
        dx11::update_constant_buffer(&context, &p.cb, &params)?;
        dx11::draw_quad_pass(
            &context,
            &p.vs,
            &p.ps,
            &p.cb,
            &[Some(source)],
            &p.common.linear_clamp_sampler,
            &target,
            w,
            h,
            &p.common.blend_opaque,
            &p.common.depth_disabled,
            &p.common.rasterizer_scissor,
            Some(clip),
        );
        Ok(())
    }
}
