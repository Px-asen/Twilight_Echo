//! Backdrop of the Apple Music style playing page.
//!
//! Apple's player builds it from the cover alone: four square copies at 125, 80, 50 and 25% of
//! the page width, the two large ones turning in place and the two small ones also travelling on
//! circular tracks, pulled through a twist, blurred and re-saturated. Which sizes move and how
//! follows the published teardown of the web player; the speeds are tuned by eye.

#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, UploadedTexture, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer,
};
#[cfg(windows)]
use anyhow::{Context, Result};
#[cfg(windows)]
use bytemuck::{Pod, Zeroable};
#[cfg(windows)]
use gpui::Dx11SurfaceContext;
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use windows::Win32::Graphics::{
    Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
        ID3D11VertexShader,
    },
    Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT},
};

const COVER_SIDE: u32 = 128;
const FADE_SECS: f32 = 1.2;
/// How quickly the drift gathers speed or comes to rest when playback changes.
const RATE_SETTLE_SECS: f64 = 0.7;

/// A small square of the cover, with none of the mastering the classic fluid page applies.
#[derive(Debug, Clone)]
pub struct DriftCover {
    revision: u64,
    pixels: Arc<[u8]>,
}

impl DriftCover {
    pub fn from_rgba(image: &image::RgbaImage) -> Self {
        let (w, h) = (image.width().max(1), image.height().max(1));
        let side = w.min(h);
        let square =
            image::imageops::crop_imm(image, (w - side) / 2, (h - side) / 2, side, side).to_image();
        let small = image::imageops::resize(
            &square,
            COVER_SIDE,
            COVER_SIDE,
            image::imageops::FilterType::Triangle,
        );
        let mut pixels = small.into_raw();
        // Transparent covers sit on black, as they do on the page.
        for p in pixels.chunks_exact_mut(4) {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = (u16::from(*c) * a / 255) as u8;
            }
            p[3] = 255;
        }
        Self::with_pixels(pixels)
    }

    pub fn solid(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self::with_pixels([r, g, b, 255].repeat((COVER_SIDE * COVER_SIDE) as usize))
    }

    fn with_pixels(pixels: Vec<u8>) -> Self {
        static REVISION: AtomicU64 = AtomicU64::new(1);
        Self {
            revision: REVISION.fetch_add(1, Ordering::Relaxed),
            pixels: pixels.into(),
        }
    }

    fn mix(&self, other: &Self, amount: f32) -> Self {
        let w = (amount.clamp(0., 1.) * 256.) as i32;
        Self::with_pixels(
            self.pixels
                .iter()
                .zip(other.pixels.iter())
                .map(|(&a, &b)| (i32::from(a) + ((i32::from(b) - i32::from(a)) * w >> 8)) as u8)
                .collect(),
        )
    }

    /// Mean colour of one quarter of the cover: top left, top right, bottom left, bottom right.
    #[cfg(any(test, not(windows)))]
    fn quarter(&self, index: usize) -> [f32; 3] {
        let half = COVER_SIDE as usize / 2;
        let (x0, y0) = (index % 2 * half, index / 2 * half);
        let mut sum = [0u64; 3];
        for y in y0..y0 + half {
            for x in x0..x0 + half {
                let at = (y * COVER_SIDE as usize + x) * 4;
                for (s, v) in sum.iter_mut().zip(&self.pixels[at..at + 3]) {
                    *s += u64::from(*v);
                }
            }
        }
        sum.map(|s| s as f32 / (half * half) as f32 / 255.)
    }
}

/// Clock and cover cross-fade of one backdrop.
#[derive(Debug, Clone)]
pub struct DriftMotion {
    time: f64,
    rate: f64,
    from: DriftCover,
    to: DriftCover,
    fade: f32,
}

impl DriftMotion {
    pub fn new(cover: DriftCover) -> Self {
        Self { time: 0., rate: 0., from: cover.clone(), to: cover, fade: 1. }
    }

    pub fn set_cover(&mut self, cover: DriftCover, immediate: bool) {
        if immediate {
            (self.from, self.to, self.fade) = (cover.clone(), cover, 1.);
        } else {
            // Skipping through tracks starts each fade from what is on screen, not from the
            // cover that never finished arriving.
            let shown = if self.fade < 1. { self.from.mix(&self.to, self.mix()) } else { self.to.clone() };
            (self.from, self.to, self.fade) = (shown, cover, 0.);
        }
    }

    pub fn advance(&mut self, dt: f64, playing: bool) {
        let target = if playing { 1. } else { 0. };
        self.rate += (target - self.rate) * (1. - (-dt / RATE_SETTLE_SECS).exp());
        if (self.rate - target).abs() < 0.01 {
            self.rate = target;
        }
        self.time += dt * self.rate;
        self.fade = (self.fade + dt as f32 / FADE_SECS).min(1.);
    }

    pub fn is_moving(&self) -> bool {
        self.rate > 0. || self.is_fading()
    }

    pub fn is_fading(&self) -> bool {
        self.fade < 1.
    }

    fn mix(&self) -> f32 {
        self.fade * self.fade * (3. - 2. * self.fade)
    }
}

/// The four copies from the bottom up, as centre x, centre y and half side in page widths plus
/// the turn in radians. `height` is the page height over its width.
fn copies(time: f64, height: f32) -> [[f32; 4]; 4] {
    let turn = |speed: f64, start: f64| (time * speed + start).rem_euclid(std::f64::consts::TAU);
    let span = height.max(1.);
    // The bottom copy has to cover the page's diagonal at any angle, also in tall windows.
    let bottom = 0.625_f32.max(0.5 * (1. + height * height).sqrt());
    let (cx, cy) = (0.5, height * 0.5);
    let track = |angle: f64, radius: f32| {
        (cx + radius * angle.cos() as f32, cy + radius * height.min(1.) * angle.sin() as f32)
    };
    let medium = track(turn(-0.11, 2.4), 0.27);
    let small = track(turn(0.16, 5.4), 0.36);
    [
        [cx, cy, bottom, turn(0.07, 0.) as f32],
        [cx * 0.78, cy * 0.8, 0.40 * span, turn(-0.13, 0.9) as f32],
        [medium.0, medium.1, 0.25 * span, turn(-0.19, 2.2) as f32],
        [small.0, small.1, 0.125 * span, turn(0.24, 4.1) as f32],
    ]
}

fn twists(time: f64, height: f32) -> [[f32; 4]; 2] {
    let sway = |speed: f64, start: f64| (time * speed + start).sin() as f32;
    [
        [0.36 + 0.06 * sway(0.05, 0.4), height * (0.46 + 0.08 * sway(0.07, 1.9)), 0.52, 1.9],
        [0.76 + 0.05 * sway(0.06, 2.7), height * (0.56 + 0.10 * sway(0.05, 0.2)), 0.42, -1.5],
    ]
}

/// GPUI surface drawing the state last handed to [`CoverDriftSurface::update`].
#[derive(Debug)]
pub struct CoverDriftSurface {
    motion: Mutex<DriftMotion>,
    #[cfg(windows)]
    renderer: Mutex<Option<Renderer>>,
}

impl CoverDriftSurface {
    pub fn new(motion: DriftMotion) -> Self {
        Self {
            motion: Mutex::new(motion),
            #[cfg(windows)]
            renderer: Mutex::new(None),
        }
    }

    pub fn update(&self, motion: &DriftMotion) {
        self.motion.lock().clone_from(motion);
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct SceneCb {
    params: [f32; 4],
    copies: [[f32; 4]; 4],
    twists: [[f32; 4]; 2],
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BlurCb {
    step: [f32; 4],
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PresentCb {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    corner_radii: [f32; 4],
    view_size: [f32; 4],
    grade: [f32; 4],
}

/// Scene width in texels; the blur leaves nothing finer than this to show.
#[cfg(windows)]
const SCENE_WIDTH: u32 = 320;
/// `fluid_blur_ps` has a 19 texel sigma, so this is a blur of about 4.5% of the page width.
#[cfg(windows)]
const BLUR_STEP: f32 = 0.76;
/// Saturation, brightness ceiling and knee. White text needs the page well below mid grey even
/// over a white cover.
#[cfg(windows)]
const GRADE: [f32; 3] = [1.5, 0.42, 0.36];

#[cfg(windows)]
#[derive(Debug)]
struct Renderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    fbo_vs: ID3D11VertexShader,
    present_vs: ID3D11VertexShader,
    scene_ps: ID3D11PixelShader,
    blur_ps: ID3D11PixelShader,
    present_ps: ID3D11PixelShader,
    scene_cb: ID3D11Buffer,
    blur_cb: ID3D11Buffer,
    present_cb: ID3D11Buffer,
    front: Option<OffscreenTarget>,
    back: Option<OffscreenTarget>,
    covers: [(u64, Option<UploadedTexture>); 2],
    /// What `front` holds, so a frame drawn for the lyrics alone does not repeat the blur.
    drawn: Option<(i64, u32, u64, u64, u32)>,
}

#[cfg(windows)]
impl Renderer {
    fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            common: CommonPipelineObjects::new(device)?,
            fbo_vs: create_vertex_shader(device, compiled_shaders::FLUID_FBO_VS)?,
            present_vs: create_vertex_shader(device, compiled_shaders::FLUID_PRESENT_VS)?,
            scene_ps: create_pixel_shader(device, compiled_shaders::COVER_DRIFT_SCENE_PS)?,
            blur_ps: create_pixel_shader(device, compiled_shaders::FLUID_BLUR_PS)?,
            present_ps: create_pixel_shader(device, compiled_shaders::COVER_DRIFT_PRESENT_PS)?,
            scene_cb: create_constant_buffer::<SceneCb>(device)?,
            blur_cb: create_constant_buffer::<BlurCb>(device)?,
            present_cb: create_constant_buffer::<PresentCb>(device)?,
            front: None,
            back: None,
            covers: [(0, None), (0, None)],
            drawn: None,
        })
    }

    fn draw_scene(&mut self, context: &ID3D11DeviceContext, m: &DriftMotion, height: f32) -> Result<OffscreenTarget> {
        let rows = ((SCENE_WIDTH as f32 * height).round() as u32).clamp(16, SCENE_WIDTH * 3);
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let front = OffscreenTarget::ensure(&mut self.front, &self.device, SCENE_WIDTH, rows, format)?.clone();
        // Thirty steps a second is well past what a blur this wide can show moving.
        let key = ((m.time * 30.) as i64, m.mix().to_bits(), m.from.revision, m.to.revision, rows);
        if self.drawn == Some(key) {
            return Ok(front);
        }
        let back = OffscreenTarget::ensure(&mut self.back, &self.device, SCENE_WIDTH, rows, format)?.clone();
        for ((revision, texture), cover) in self.covers.iter_mut().zip([&m.from, &m.to]) {
            if *revision != cover.revision {
                UploadedTexture::upload(
                    texture, &self.device, context, COVER_SIDE, COVER_SIDE,
                    DXGI_FORMAT_R8G8B8A8_UNORM, &cover.pixels, COVER_SIDE * 4,
                )?;
                *revision = cover.revision;
            }
        }
        update_constant_buffer(context, &self.scene_cb, &SceneCb {
            params: [height, m.mix(), 0., 0.],
            copies: copies(m.time, height),
            twists: twists(m.time, height),
        })?;
        let srvs = [0, 1].map(|i| self.covers[i].1.as_ref().map(|t| t.srv.clone()));
        let c = &self.common;
        let pass = |ps, cb, srvs: &[_], out: &OffscreenTarget| {
            unbind_ps_srvs(context);
            draw_quad_pass(
                context, &self.fbo_vs, ps, cb, srvs, &c.linear_clamp_sampler, &out.rtv,
                SCENE_WIDTH, rows, &c.blend_opaque, &c.depth_disabled, &c.rasterizer_none, None,
            );
        };
        pass(&self.scene_ps, &self.scene_cb, &srvs, &front);
        update_constant_buffer(context, &self.blur_cb, &BlurCb { step: [BLUR_STEP / SCENE_WIDTH as f32, 0., 0., 0.] })?;
        pass(&self.blur_ps, &self.blur_cb, &[Some(front.srv.clone())], &back);
        update_constant_buffer(context, &self.blur_cb, &BlurCb { step: [0., BLUR_STEP / rows as f32, 0., 0.] })?;
        pass(&self.blur_ps, &self.blur_cb, &[Some(back.srv.clone())], &front);
        self.drawn = Some(key);
        Ok(front)
    }

    fn paint(
        &mut self,
        context: &ID3D11DeviceContext,
        target: &ID3D11RenderTargetView,
        ctx: &Dx11SurfaceContext,
        motion: &DriftMotion,
    ) -> Result<()> {
        let (b, mask, r) = (&ctx.bounds, &ctx.content_mask.bounds, &ctx.corner_radii);
        let (w, h) = (b.size.width.0.max(1.), b.size.height.0.max(1.));
        let scene = self.draw_scene(context, motion, (h / w).clamp(0.05, 3.))?;
        let (vw, vh) = (ctx.viewport_width.max(1), ctx.viewport_height.max(1));
        update_constant_buffer(context, &self.present_cb, &PresentCb {
            rect_px: [b.origin.x.0, b.origin.y.0, w, h],
            clip_px: [mask.origin.x.0, mask.origin.y.0, mask.size.width.0, mask.size.height.0],
            corner_radii: [r.top_left.0, r.top_right.0, r.bottom_right.0, r.bottom_left.0],
            view_size: [vw as f32, vh as f32, 0., 0.],
            grade: [GRADE[0], GRADE[1], GRADE[2], 1.],
        })?;
        unbind_ps_srvs(context);
        let c = &self.common;
        draw_quad_pass(
            context, &self.present_vs, &self.present_ps, &self.present_cb, &[Some(scene.srv)],
            &c.linear_clamp_sampler, target, vw, vh, &c.blend_alpha, &c.depth_disabled,
            &c.rasterizer_scissor, Some(content_mask_to_scissor(&ctx.content_mask, vw, vh)),
        );
        Ok(())
    }
}

#[cfg(windows)]
impl gpui::CustomGpuSurface for CoverDriftSurface {
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        // SAFETY: the renderer lends valid COM pointers for the duration of this call.
        let (device, context, target) = unsafe {
            (
                clone_borrowed_com::<ID3D11Device>(ctx.device).context("cover drift needs a device")?,
                clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context)
                    .context("cover drift needs a device context")?,
                clone_borrowed_com::<ID3D11RenderTargetView>(ctx.render_target_view)
                    .context("cover drift needs a render target")?,
            )
        };
        let motion = self.motion.lock().clone();
        let mut slot = self.renderer.lock();
        if slot.as_ref().is_none_or(|r| !same_com_device(&r.device, ctx.device)) {
            *slot = Some(Renderer::new(&device)?);
        }
        slot.as_mut().expect("renderer was just created").paint(&context, &target, ctx, &motion)
    }
}

#[cfg(not(windows))]
impl gpui::CustomGpuSurface for CoverDriftSurface {
    fn paint_gpui(&self, w: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        use gpui::{Rgba, fill, linear_color_stop, linear_gradient};
        let m = self.motion.lock();
        let shade = |i: usize, a: f32| {
            let (p, q) = (m.from.quarter(i), m.to.quarter(i));
            let c: [f32; 3] = std::array::from_fn(|j| p[j] + (q[j] - p[j]) * m.mix());
            let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let [r, g, b] = c.map(|v| (luma + (v - luma) * 1.5).max(0.) * 0.42 / (luma + 0.36));
            Rgba { r, g, b, a }
        };
        let turn = (m.time * 4.) as f32;
        for (angle, from, to) in [
            (120. + turn, shade(0, 1.), shade(3, 1.)),
            (215. - 0.7 * turn, shade(1, 0.75), shade(1, 0.)),
            (330. + 0.5 * turn, shade(2, 0.7), shade(2, 0.)),
        ] {
            w.paint_quad(fill(bounds, linear_gradient(angle.rem_euclid(360.),
                linear_color_stop(from, 0.), linear_color_stop(to, 1.))).corner_radii(corners));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bottom_copy_covers_the_page_at_every_angle() {
        for height in [0.4_f32, 0.5625, 0.625, 1., 1.6] {
            let half_diagonal = 0.5 * (1. + height * height).sqrt();
            assert!(copies(0., height)[0][2] >= half_diagonal, "page {height}");
        }
    }

    #[test]
    fn only_the_two_small_copies_travel() {
        let (a, b) = (copies(0., 0.6), copies(9., 0.6));
        assert_eq!((a[0][..3].to_vec(), a[1][..3].to_vec()), (b[0][..3].to_vec(), b[1][..3].to_vec()));
        assert!(a[2][0] != b[2][0] && a[3][0] != b[3][0]);
        assert!(a.iter().zip(&b).all(|(a, b)| a[3] != b[3]));
    }

    #[test]
    fn pausing_brings_the_drift_to_rest_and_resuming_continues_from_there() {
        let mut m = DriftMotion::new(DriftCover::solid(0x336699));
        assert!(!m.is_moving());
        (0..120).for_each(|_| m.advance(1. / 60., true));
        let playing = m.time;
        assert!(playing > 1. && m.is_moving());
        (0..600).for_each(|_| m.advance(1. / 60., false));
        let rest = m.time;
        assert!(rest > playing && !m.is_moving());
        m.advance(1. / 60., false);
        assert_eq!(m.time, rest);
    }

    #[test]
    fn a_skip_during_the_fade_starts_from_the_colour_on_screen() {
        let mut m = DriftMotion::new(DriftCover::solid(0));
        m.set_cover(DriftCover::solid(0xff0000), false);
        m.advance(f64::from(FADE_SECS) / 2., false);
        m.set_cover(DriftCover::solid(0x0000ff), false);
        let shown = m.from.quarter(0);
        assert!((shown[0] - 0.5).abs() < 0.02 && shown[2] == 0., "{shown:?}");
        assert!(m.is_fading());
    }

    #[cfg(windows)]
    #[test]
    fn white_covers_stay_dark_and_black_covers_stay_black() {
        use crate::dx11::{Dx11Context, readback_texture_rgba};
        use gpui::{Bounds, ContentMask, Corners, ScaledPixels, point, size};
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
        use windows::core::Interface;
        let gpu = Dx11Context::new_headless().unwrap();
        let mut out = None;
        let target = OffscreenTarget::ensure(&mut out, &gpu.device, 320, 200, DXGI_FORMAT_B8G8R8A8_UNORM)
            .unwrap()
            .clone();
        let px = ScaledPixels;
        let bounds = Bounds { origin: point(px(0.), px(0.)), size: size(px(320.), px(200.)) };
        let ctx = Dx11SurfaceContext {
            device: gpu.device.as_raw(),
            device_context: gpu.context.as_raw(),
            render_target_view: target.rtv.as_raw(),
            depth_stencil_view: std::ptr::null_mut(),
            backdrop_srv: std::ptr::null_mut(),
            backdrop_texture: std::ptr::null_mut(),
            backdrop_frame_id: 0,
            viewport_width: 320,
            viewport_height: 200,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::all(px(0.)),
            depth: 0.,
        };
        let mut brightest = |rgb| {
            let surface = CoverDriftSurface::new(DriftMotion::new(DriftCover::solid(rgb)));
            gpui::CustomGpuSurface::paint_dx11(&surface, &ctx).unwrap();
            let image = readback_texture_rgba(&gpu.device, &gpu.context, &target.texture).unwrap();
            assert!(image.pixels().all(|p| p.0[3] == 255), "the page has no transparent holes");
            image.pixels().map(|p| p.0[0].max(p.0[1]).max(p.0[2])).max().unwrap()
        };
        assert!((60..100).contains(&brightest(0xffffff)));
        assert!(brightest(0x000000) <= 1);
    }
}
