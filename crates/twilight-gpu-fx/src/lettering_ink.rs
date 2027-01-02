//! Colours the welcome lettering. The first surface of a pair saves the backdrop and clears
//! the lettering area; GPUI then paints the strokes as white coverage; the second surface lays
//! the colour ramp, halo, nib light and glint over that coverage and restores the backdrop
//! beneath it.
use crate::dx11::{self, CommonPipelineObjects, OffscreenTarget};
use anyhow::{Context, Result};
use gpui::{CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};

/// What the composite pass draws, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetteringInk {
    /// The box the colour ramp spans: x, y, width, height.
    pub ink_box: [f32; 4],
    /// Nib light: x, y, strength (0..1), radius.
    pub tip: [f32; 4],
    /// Glint: centre across the box (0..1, may lie outside), half width, strength, slant.
    pub sheen: [f32; 4],
    /// Halo strength, halo radius, whiteness of halo and nib light.
    pub glow: [f32; 3],
    /// Ramp stops: red, green, blue (sRGB 0..1) and position across the box.
    pub stops: [[f32; 4]; 12],
    /// Group opacity.
    pub opacity: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    viewport: [f32; 4],
    area: [f32; 4],
    ink_box: [f32; 4],
    tip: [f32; 4],
    sheen: [f32; 4],
    glow: [f32; 4],
    stops: [[f32; 4]; 12],
}

#[derive(Debug)]
struct Program {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    before: Option<OffscreenTarget>,
}

#[derive(Clone, Default, Debug)]
struct Cache(Arc<Mutex<Option<Program>>>);

type Pool = Mutex<Vec<Cache>>;
thread_local! {
    static POOL: std::cell::RefCell<std::sync::Weak<Pool>> = Default::default();
}

/// One half of a lettering pair; see [`LetteringInkSurface::pair`].
#[derive(Debug)]
pub struct LetteringInkSurface {
    pool: Arc<Pool>,
    capture: Arc<Mutex<Option<Cache>>>,
    ink: Option<LetteringInk>,
}

impl LetteringInkSurface {
    /// Paint the first surface, then the strokes in opaque white, then the second surface,
    /// all with the same bounds and inside one layer.
    pub fn pair(ink: LetteringInk) -> [Arc<Self>; 2] {
        let pool = POOL.with(|p| {
            let mut weak = p.borrow_mut();
            if let Some(pool) = weak.upgrade() {
                return pool;
            }
            let pool = Arc::new(Pool::default());
            *weak = Arc::downgrade(&pool);
            pool
        });
        let capture = Arc::new(Mutex::new(None));
        [None, Some(ink)].map(|ink| Arc::new(Self { pool: pool.clone(), capture: capture.clone(), ink }))
    }
}

impl CustomGpuSurface for LetteringInkSurface {
    fn needs_backdrop(&self) -> bool {
        true
    }

    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let mut slot = self.capture.lock();
        match self.ink {
            None => {
                let cache = slot.take().or_else(|| self.pool.lock().pop()).unwrap_or_default();
                let result = draw(&cache, ctx, None);
                // Only a completed capture may be composited.
                if result.is_ok() {
                    *slot = Some(cache);
                } else {
                    self.pool.lock().push(cache);
                }
                result
            }
            Some(ink) => {
                let Some(cache) = slot.take() else { return Ok(()) };
                let result = draw(&cache, ctx, Some(&ink));
                self.pool.lock().push(cache);
                result
            }
        }
    }
}

fn draw(cache: &Cache, ctx: &Dx11SurfaceContext, ink: Option<&LetteringInk>) -> Result<()> {
    let (device, context, backdrop) = unsafe {
        (
            dx11::clone_borrowed_com::<ID3D11Device>(ctx.device).context("lettering device")?,
            dx11::clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context).context("lettering context")?,
            dx11::clone_borrowed_com::<ID3D11Texture2D>(ctx.backdrop_texture).context("lettering backdrop")?,
        )
    };
    let mut holder = cache.0.lock();
    if holder.as_ref().is_none_or(|p| !dx11::same_com_device(&p.device, ctx.device)) {
        *holder = Some(Program {
            device: device.clone(),
            common: CommonPipelineObjects::new(&device)?,
            vs: dx11::create_vertex_shader(&device, dx11::compiled_shaders::LYRIC_FULLSCREEN_VS)?,
            ps: dx11::create_pixel_shader(&device, dx11::compiled_shaders::LETTERING_INK_PS)?,
            cb: dx11::create_constant_buffer::<Params>(&device)?,
            before: None,
        });
    }
    let program = holder.as_mut().unwrap();
    if ink.is_none() {
        let mut desc = Default::default();
        unsafe { backdrop.GetDesc(&mut desc) };
        let before = OffscreenTarget::ensure(&mut program.before, &device, desc.Width, desc.Height, desc.Format)?;
        unsafe { context.CopyResource(&before.texture, &backdrop) };
    }
    let before = program.before.as_ref().context("lettering capture is missing")?;
    if before.width != ctx.viewport_width || before.height != ctx.viewport_height {
        anyhow::bail!("lettering capture no longer matches the target");
    }
    let target = unsafe { dx11::clone_borrowed_com(ctx.render_target_view) }.context("lettering target")?;
    let current = unsafe { dx11::clone_borrowed_com::<ID3D11ShaderResourceView>(ctx.backdrop_srv) }
        .context("lettering current frame")?;
    let bounds = ctx.bounds.intersect(&ctx.content_mask.bounds);
    let clip = dx11::content_mask_to_scissor(&gpui::ContentMask { bounds }, ctx.viewport_width, ctx.viewport_height);
    if clip.left >= clip.right || clip.top >= clip.bottom {
        return Ok(());
    }
    let b = ctx.bounds;
    let (mode, ink) = match ink {
        Some(ink) => (2., *ink),
        None => (1., LetteringInk { ink_box: [0.; 4], tip: [0.; 4], sheen: [0.; 4], glow: [0.; 3], stops: [[0.; 4]; 12], opacity: 0. }),
    };
    dx11::update_constant_buffer(
        &context,
        &program.cb,
        &Params {
            viewport: [
                ctx.viewport_width as f32,
                ctx.viewport_height as f32,
                mode,
                ink.opacity.clamp(0., 1.),
            ],
            area: [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0],
            ink_box: ink.ink_box,
            tip: ink.tip,
            sheen: ink.sheen,
            glow: [ink.glow[0], ink.glow[1], ink.glow[2], 0.],
            stops: ink.stops,
        },
    )?;
    dx11::draw_quad_pass(
        &context,
        &program.vs,
        &program.ps,
        &program.cb,
        &[Some(before.srv.clone()), Some(current)],
        &program.common.linear_clamp_sampler,
        &target,
        ctx.viewport_width,
        ctx.viewport_height,
        &program.common.blend_opaque,
        &program.common.depth_disabled,
        &program.common.rasterizer_scissor,
        Some(clip),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, ContentMask, Corners, ScaledPixels, point, size};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
    use windows_core::Interface;

    #[test]
    fn coverage_takes_the_ramp_and_the_backdrop_survives_outside_it() {
        let gpu = dx11::Dx11Context::new_headless().unwrap();
        let (w, h) = (64u32, 16u32);
        let base = [30u8, 60, 90, 255];
        let (before, before_srv) = dx11::create_rgba_texture(&gpu.device, w, h, &base.repeat((w * h) as usize)).unwrap();
        let mut output = None;
        let output = OffscreenTarget::ensure(&mut output, &gpu.device, w, h, DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
        let bounds = Bounds::new(point(ScaledPixels(8.), ScaledPixels(0.)), size(ScaledPixels(48.), ScaledPixels(16.)));
        let mut ctx = Dx11SurfaceContext {
            device: gpu.device.as_raw(),
            device_context: gpu.context.as_raw(),
            render_target_view: output.rtv.as_raw(),
            depth_stencil_view: std::ptr::null_mut(),
            backdrop_srv: before_srv.as_raw(),
            backdrop_texture: before.as_raw(),
            backdrop_frame_id: 0,
            viewport_width: w,
            viewport_height: h,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::default(),
            depth: 0.,
        };
        unsafe { gpu.context.ClearRenderTargetView(&output.rtv, &[1., 0., 0., 1.]) };
        let mut stops = [[0.; 4]; 12];
        for (i, s) in stops.iter_mut().enumerate() {
            let x = i as f32 / 11.;
            *s = [x, 0.5, 1. - x, x];
        }
        let [begin, end] = LetteringInkSurface::pair(LetteringInk {
            ink_box: [8., 0., 48., 16.],
            tip: [0.; 4],
            sheen: [0.; 4],
            glow: [0.; 3],
            stops,
            opacity: 1.,
        });
        begin.paint_dx11(&ctx).unwrap();
        let cleared = gpu.readback_rgba(&output.texture).unwrap();
        assert_eq!(cleared.get_pixel(30, 8).0, [0, 0, 0, 0]);
        assert_eq!(cleared.get_pixel(2, 8).0, [255, 0, 0, 255]);
        // White coverage on the left half of the cleared area, nothing on the right.
        let mut strokes = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                strokes.extend_from_slice(if (8..32).contains(&x) { &[255u8, 255, 255, 255] } else { &[0u8, 0, 0, 0] });
            }
        }
        let (fg, fg_srv) = dx11::create_rgba_texture(&gpu.device, w, h, &strokes).unwrap();
        ctx.backdrop_texture = fg.as_raw();
        ctx.backdrop_srv = fg_srv.as_raw();
        end.paint_dx11(&ctx).unwrap();
        let out = gpu.readback_rgba(&output.texture).unwrap();
        let inked = out.get_pixel(12, 8).0;
        let expected_red = ((12.5 - 8.) / 48. * 255.) as i16;
        assert!((i16::from(inked[0]) - expected_red).abs() <= 3, "{inked:?}");
        assert!((i16::from(inked[1]) - 128).abs() <= 2 && inked[3] == 255, "{inked:?}");
        assert_eq!(out.get_pixel(48, 8).0, base);
        assert_eq!(out.get_pixel(2, 8).0, [255, 0, 0, 255]);
    }
}
