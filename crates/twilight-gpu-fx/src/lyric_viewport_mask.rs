//! The PlayingMusic scroll mask composites the complete native lyric group.
use crate::dx11::{self, CommonPipelineObjects, OffscreenTarget};
use anyhow::{Context, Result};
use gpui::{CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};

#[derive(Debug)]
struct Program {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    before: Option<OffscreenTarget>,
    captured: Option<u64>,
}

#[derive(Clone, Default, Debug)]
pub struct LyricViewportMaskCache(Arc<Mutex<Option<Program>>>);

#[derive(Clone, Debug)]
pub struct LyricViewportMaskSurface {
    pub cache: LyricViewportMaskCache,
    pub generation: u64,
    pub capture: bool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params { viewport: [f32; 4], effect: [f32; 4] }

impl CustomGpuSurface for LyricViewportMaskSurface {
    fn needs_backdrop(&self) -> bool { true }
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        self.composite(ctx, -1., false)
    }
}
impl LyricViewportMaskSurface {
    fn composite(&self, ctx: &Dx11SurfaceContext, opacity: f32, isolated:bool) -> Result<()> {
        let (device, context, backdrop) = unsafe {
            (
                dx11::clone_borrowed_com::<ID3D11Device>(ctx.device).context("lyric mask device")?,
                dx11::clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context).context("lyric mask context")?,
                dx11::clone_borrowed_com::<ID3D11Texture2D>(ctx.backdrop_texture).context("lyric mask backdrop")?,
            )
        };
        let mut holder = self.cache.0.lock();
        if holder.as_ref().is_none_or(|p| !dx11::same_com_device(&p.device, ctx.device)) {
            *holder = Some(Program {
                device: device.clone(), common: CommonPipelineObjects::new(&device)?,
                vs: dx11::create_vertex_shader(&device, dx11::compiled_shaders::LYRIC_FULLSCREEN_VS)?,
                ps: dx11::create_pixel_shader(&device, dx11::compiled_shaders::LYRIC_VIEWPORT_MASK_PS)?,
                cb: dx11::create_constant_buffer::<Params>(&device)?, before: None, captured: None,
            });
        }
        let program = holder.as_mut().unwrap();
        if self.capture {
            // A new frame invalidates the old capture before any fallible work.
            program.captured = None;
            let mut desc = Default::default();
            unsafe { backdrop.GetDesc(&mut desc); }
            let before = OffscreenTarget::ensure(&mut program.before, &device, desc.Width, desc.Height, desc.Format)?;
            unsafe { context.CopyResource(&before.texture, &backdrop); }
            program.captured = Some(self.generation);
            if !isolated {return Ok(());} // A filtered layer first clears its drawing area to transparent.
        }
        if program.captured != Some(self.generation) { return Ok(()); }
        let before = program.before.as_ref().context("lyric mask capture is missing")?;
        if before.width != ctx.viewport_width || before.height != ctx.viewport_height { return Ok(()); }
        let target = unsafe { dx11::clone_borrowed_com(ctx.render_target_view) }.context("lyric mask target")?;
        let current = unsafe { dx11::clone_borrowed_com::<ID3D11ShaderResourceView>(ctx.backdrop_srv) }.context("lyric mask current frame")?;
        let clip = dx11::content_mask_to_scissor(&gpui::ContentMask { bounds: ctx.bounds.intersect(&ctx.content_mask.bounds) }, ctx.viewport_width, ctx.viewport_height);
        if clip.left >= clip.right || clip.top >= clip.bottom { return Ok(()); }
        dx11::update_constant_buffer(&context, &program.cb, &Params {
            viewport: [ctx.viewport_width as f32, ctx.viewport_height as f32, ctx.bounds.origin.y.0, ctx.bounds.size.height.0],
            effect: [opacity,if !isolated {0.} else if self.capture {1.} else {2.},0.,0.],
        })?;
        dx11::draw_quad_pass(
            &context, &program.vs, &program.ps, &program.cb,
            &[Some(before.srv.clone()), Some(current)], &program.common.linear_clamp_sampler,
            &target, ctx.viewport_width, ctx.viewport_height,
            &program.common.blend_opaque, &program.common.depth_disabled,
            &program.common.rasterizer_scissor, Some(clip),
        );
        Ok(())
    }
}

// A pair owns its backdrop between draw commands, even inside a replayed, nested
// snapshot. Neighboring surfaces and successive frames reuse the same DX11 resources.
type Pool = Mutex<Vec<LyricViewportMaskCache>>;
thread_local! {
    static OPACITY_POOL: std::cell::RefCell<std::sync::Weak<Pool>> = Default::default();
}

#[derive(Debug)]
pub struct GroupOpacitySurface {
    pool: Arc<Pool>,
    capture: Arc<Mutex<Option<LyricViewportMaskCache>>>,
    alpha: Option<f32>,
    isolated:bool,
}

impl GroupOpacitySurface {
    pub fn pair(opacity: f32) -> [Arc<Self>; 2] {Self::make(opacity,false)}
    /// Save the backdrop, paint a group against transparent, then restore it
    /// beneath the filtered premultiplied pixels. The backdrop itself stays sharp.
    pub fn filtered_pair(opacity:f32)->[Arc<Self>;2] {Self::make(opacity,true)}
    fn make(opacity:f32,isolated:bool)->[Arc<Self>;2]{
        let pool=OPACITY_POOL.with(|p| {
            let mut weak=p.borrow_mut();
            if let Some(pool)=weak.upgrade(){return pool}
            let pool=Arc::new(Pool::default());
            *weak=Arc::downgrade(&pool); pool
        });
        let capture=Arc::new(Mutex::new(None));
        [None, Some(opacity.clamp(0.,1.))].map(|alpha| Arc::new(Self {pool:pool.clone(),capture:capture.clone(),alpha,isolated}))
    }
}

impl CustomGpuSurface for GroupOpacitySurface {
    fn needs_backdrop(&self)->bool {true}
    fn paint_dx11(&self, ctx:&Dx11SurfaceContext)->Result<()> {
        let mut slot=self.capture.lock();
        if let Some(alpha)=self.alpha {
            if let Some(cache)=slot.take(){
                let pass=LyricViewportMaskSurface{cache,generation:0,capture:false};
                let result=pass.composite(ctx,alpha,self.isolated);
                self.pool.lock().push(pass.cache);
                result?;
            }
        } else {
            let cache=slot.take().or_else(||self.pool.lock().pop()).unwrap_or_default();
            let pass=LyricViewportMaskSurface{cache,generation:0,capture:true};
            pass.composite(ctx,1.,self.isolated)?;
            *slot=Some(pass.cache);
        }
        Ok(())
    }
}

/// Original six stops: 0/.26/1/1/.26/0 at 0/6/18/82/94/100%.
pub fn lyric_viewport_alpha(position: f32) -> f32 {
    let edge = position.min(1. - position).max(0.);
    if edge < 0.06 { edge * (0.26 / 0.06) }
    else if edge < 0.18 { 0.26 + (edge - 0.06) * (0.74 / 0.12) }
    else { 1. }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_core::Interface;
    #[test]
    fn original_six_stops_and_intermediate_coverage_are_symmetric() {
        for (position, alpha) in [(0.,0.),(0.03,0.13),(0.06,0.26),(0.12,0.63),(0.18,1.),(0.5,1.)] {
            assert!((lyric_viewport_alpha(position)-alpha).abs()<1e-5);
            assert!((lyric_viewport_alpha(1.-position)-alpha).abs()<1e-5);
        }
        assert_eq!(lyric_viewport_alpha(-0.1),0.);
        assert_eq!(lyric_viewport_alpha(1.1),0.);
    }

    #[test]
    fn gpu_group_mask_matches_pixel_center_coverage_and_rejects_stale_capture() {
        use gpui::{Bounds, ContentMask, Corners, ScaledPixels, point, size};
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
        let gpu = dx11::Dx11Context::new_headless().unwrap();
        let base = [20u8,40,60,255];
        let group = [200u8,100,220,255];
        let pixels = |rgba: [u8;4]| rgba.repeat(32*100);
        let (before, before_srv) = dx11::create_rgba_texture(&gpu.device,32,100,&pixels(base)).unwrap();
        let (after, after_srv) = dx11::create_rgba_texture(&gpu.device,32,100,&pixels(group)).unwrap();
        let mut output = None;
        let output = OffscreenTarget::ensure(&mut output,&gpu.device,32,100,DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
        let bounds = Bounds::new(point(ScaledPixels(0.),ScaledPixels(0.)),size(ScaledPixels(32.),ScaledPixels(100.)));
        let mut ctx = Dx11SurfaceContext {
            device:gpu.device.as_raw(),device_context:gpu.context.as_raw(),render_target_view:output.rtv.as_raw(),
            depth_stencil_view:std::ptr::null_mut(),backdrop_srv:before_srv.as_raw(),backdrop_texture:before.as_raw(),
            viewport_width:32,viewport_height:100,bounds,content_mask:ContentMask{bounds},corner_radii:Corners::default(),depth:0.,
        };
        let cache = LyricViewportMaskCache::default();
        LyricViewportMaskSurface{cache:cache.clone(),generation:1,capture:true}.paint_dx11(&ctx).unwrap();
        ctx.backdrop_srv=after_srv.as_raw();ctx.backdrop_texture=after.as_raw();
        LyricViewportMaskSurface{cache:cache.clone(),generation:1,capture:false}.paint_dx11(&ctx).unwrap();
        let result=gpu.readback_rgba(&output.texture).unwrap();
        for y in [0,2,5,11,17,49,81,88,93,99] {
            let alpha=lyric_viewport_alpha((y as f32+0.5)/100.);
            let actual=result.get_pixel(16,y).0;
            for c in 0..4 {
                let expected=(f32::from(base[c])+(f32::from(group[c])-f32::from(base[c]))*alpha).round() as i16;
                assert!((i16::from(actual[c])-expected).abs()<=1,"row {y}, channel {c}: {actual:?}");
            }
        }
        // A failed/new generation must never reuse a previous frame's base.
        unsafe { gpu.context.ClearRenderTargetView(&output.rtv,&[0.,0.,0.,0.]); }
        LyricViewportMaskSurface{cache,generation:2,capture:false}.paint_dx11(&ctx).unwrap();
        assert!(gpu.readback_rgba(&output.texture).unwrap().pixels().all(|p|p.0==[0,0,0,0]));
        // A CSS foreground blur sees transparent, not the shell below it. Resolve
        // a known premultiplied input through the very same production pair.
        ctx.bounds=Bounds::new(point(ScaledPixels(4.),ScaledPixels(12.)),size(ScaledPixels(24.),ScaledPixels(64.)));
        ctx.backdrop_texture=before.as_raw();ctx.backdrop_srv=before_srv.as_raw();
        unsafe {gpu.context.ClearRenderTargetView(&output.rtv,&[1.,0.,0.,1.]);}
        let pair=GroupOpacitySurface::filtered_pair(0.6);
        pair[0].paint_dx11(&ctx).unwrap();
        let cleared=gpu.readback_rgba(&output.texture).unwrap();
        assert_eq!(cleared.get_pixel(16,40).0,[0,0,0,0]);
        assert_eq!(cleared.get_pixel(0,0).0,[255,0,0,255]);
        let ink=[100,30,6,128];
        let (fg,srv)=dx11::create_rgba_texture(&gpu.device,32,100,&pixels(ink)).unwrap();
        ctx.backdrop_texture=fg.as_raw();ctx.backdrop_srv=srv.as_raw();
        pair[1].paint_dx11(&ctx).unwrap();
        let mixed=gpu.readback_rgba(&output.texture).unwrap();
        for c in 0..4 {
            let expected=(ink[c] as f32*0.6 + base[c] as f32*(1.-0.6*128./255.)).round() as i16;
            assert!((i16::from(mixed.get_pixel(16,40).0[c])-expected).abs()<=1);
        }
        assert_eq!(mixed.get_pixel(0,0).0,[255,0,0,255]);
    }
}
