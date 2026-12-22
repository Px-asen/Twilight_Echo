//! Native rasterization of the welcome scene's decorative CSS layers. Only
//! the three radial blur profiles change on resize. Motion is supplied by the
//! UI clock; this renderer never starts or advances an independent animation.
#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, clone_borrowed_com, compiled_shaders, content_mask_to_scissor,
    create_constant_buffer, create_pixel_shader, create_rgba_texture, create_vertex_shader,
    draw_quad_pass, same_com_device, update_constant_buffer,
};
#[cfg(windows)]
use anyhow::{Context, Result};
#[cfg(windows)]
use bytemuck::{Pod, Zeroable};
use gpui::CustomGpuSurface;
#[cfg(windows)]
use gpui::Dx11SurfaceContext;
use parking_lot::Mutex;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11VertexShader,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Blob {
    pub center: [f32; 2],
    pub radius: f32,
    pub sigma: f32,
    pub scale: f32,
    pub alpha: f32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct SkyFrame {
    pub dpi: f32,
    pub base: [f32; 4],
    pub accent: [f32; 4],
    pub pink: [f32; 4],
    pub cyan: [f32; 4],
    pub blobs: [Blob; 3],
    pub halo: [f32; 4],
    pub ring: [f32; 4],
    pub ring_scale: f32,
    pub ring_alpha: f32,
    pub dark: bool,
    pub grain_alpha: f32,
    pub backdrop: [f32; 4],
}
#[cfg(windows)]
#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Uniforms {
    rect: [f32; 4],
    view: [f32; 4],
    base: [f32; 4],
    accent: [f32; 4],
    pink: [f32; 4],
    cyan: [f32; 4],
    blobs: [[f32; 4]; 3],
    halo: [f32; 4],
    ring: [f32; 4],
    detail: [f32; 4],
    backdrop: [f32; 4],
}
#[derive(Debug, Default)]
pub struct WelcomeSky {
    frame: Mutex<SkyFrame>,
    renderer: Mutex<Option<Renderer>>,
}
impl WelcomeSky {
    pub fn update(&self, frame: SkyFrame) {
        *self.frame.lock() = frame
    }
}
#[cfg(windows)]
#[derive(Debug)]
struct Renderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    ratios: [f32; 3],
    profiles: ID3D11ShaderResourceView,
    grain: ID3D11ShaderResourceView,
}
#[cfg(not(windows))]
#[derive(Debug)]
struct Renderer {
    ratios: [f32; 3],
    colors: [[f32; 4]; 3],
    disks: [std::sync::Arc<gpui::RenderImage>; 3],
    grain: std::sync::Arc<gpui::RenderImage>,
}
fn radial_profiles(ratios: [f32; 3]) -> Vec<u8> {
    // Circular convolution of max(1-r,0) with a normalized two-dimensional Gaussian.
    const N: isize = 15;
    let weights: Vec<_> = (-N..=N)
        .map(|i| {
            let x = i as f32 * 3.75 / N as f32;
            (x, (-0.5 * x * x).exp())
        })
        .collect();
    let denom = weights.iter().map(|p| p.1).sum::<f32>().powi(2);
    let mut v = Vec::with_capacity(512 * 4);
    for index in 0..512 {
        for ratio in ratios {
            let r = index as f32 / 511. * (1. + 4. * ratio);
            let mut integral = 0.;
            if ratio == 0. {
                integral = (1. - r).max(0.)
            } else {
                for &(x, wx) in &weights {
                    for &(y, wy) in &weights {
                        let xx = r + ratio * x;
                        let yy = ratio * y;
                        integral += wx * wy * (1. - (xx * xx + yy * yy).sqrt()).max(0.);
                    }
                }
                integral /= denom;
            }
            v.push((integral * 255.).round().clamp(0., 255.) as u8);
        }
        v.push(255);
    }
    v
}
impl CustomGpuSurface for WelcomeSky {
    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut gpui::Window, b: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        use crate::portable::{disk, paint_disk, texture};
        use gpui::{Bounds, Rgba, fill, point, px, size};
        let f = *self.frame.lock();
        let ratios = f.blobs.map(|blob| blob.sigma / blob.radius.max(1.));
        let colors = [f.accent, f.pink, f.cyan];
        let mut cached = self.renderer.lock();
        if cached.as_ref().is_none_or(|r| r.ratios != ratios || r.colors != colors) {
            let profiles = radial_profiles(ratios);
            let disks = std::array::from_fn(|i| {
                let mut color = colors[i];
                color[3] = 1.;
                disk(color, |d| profiles[(d * 511.).round() as usize * 4 + i] as f32 / 255.)
            });
            let tile = image::load_from_memory(include_bytes!("../assets/welcome-grain.png"))
                .expect("bundled welcome grain").to_rgba8();
            *cached = Some(Renderer { ratios, colors, disks, grain: texture(tile) });
        }
        let renderer = cached.as_ref().unwrap();
        let rgba = |[r,g,b,_]: [f32;4], a| Rgba { r, g, b, a };
        w.paint_quad(fill(b, rgba(f.base, 1.)).corner_radii(corners));
        for (blob, image) in f.blobs.iter().zip(&renderer.disks) {
            paint_disk(w, b, corners, image, blob.center, (blob.radius + 4. * blob.sigma) * blob.scale, blob.alpha);
        }
        let [cx, cy, inner, outer] = f.ring;
        for (radius, alpha) in [(inner, 0.14), (outer, 0.07)] {
            let center = b.origin + point(px(cx), px(cy));
            let r = px(radius);
            let rect = Bounds::new(center - point(r, r), size(2. * r, 2. * r));
            w.paint_quad(gpui::outline(rect, rgba(f.accent, alpha * f.ring_alpha), gpui::BorderStyle::default())
                .border_widths(px(f.ring_scale)).corner_radii(r));
        }
        let [x, y, width, height] = f.backdrop;
        w.with_element_opacity(Some(f.grain_alpha), |w| {
            for row in 0..(height / 140.).ceil() as usize {
                for col in 0..(width / 140.).ceil() as usize {
                    let p = b.origin + point(px(x + col as f32 * 140.), px(y + row as f32 * 140.));
                    let tile = Bounds::new(p, size(px(140.), px(140.)));
                    if let Err(error) = w.paint_image_subpixel(b, tile, corners, renderer.grain.clone(), 0, false) {
                        tracing::warn!(%error, "sky grain upload failed");
                        return;
                    }
                }
            }
        });
    }

    #[cfg(windows)]
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let device: ID3D11Device =
            unsafe { clone_borrowed_com(ctx.device) }.context("welcome device")?;
        let context: ID3D11DeviceContext =
            unsafe { clone_borrowed_com(ctx.device_context) }.context("welcome context")?;
        let rtv: ID3D11RenderTargetView =
            unsafe { clone_borrowed_com(ctx.render_target_view) }.context("welcome target")?;
        let f = *self.frame.lock();
        let ratios = f.blobs.map(|v| v.sigma / v.radius.max(1.));
        let mut cached = self.renderer.lock();
        if cached
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device))
        {
            // The original SVG noise tile from OnboardingWizard.css, rasterized once.
            let tile =
                image::load_from_memory(include_bytes!("../assets/welcome-grain.png"))?.to_rgba8();
            *cached = Some(Renderer {
                device: device.clone(),
                common: CommonPipelineObjects::new(&device)?,
                vs: create_vertex_shader(&device, compiled_shaders::AMBIENT_VS)?,
                ps: create_pixel_shader(&device, compiled_shaders::WELCOME_SKY_PS)?,
                cb: create_constant_buffer::<Uniforms>(&device)?,
                ratios,
                profiles: create_rgba_texture(&device, 512, 1, &radial_profiles(ratios))?.1,
                grain: create_rgba_texture(&device, tile.width(), tile.height(), tile.as_raw())?.1,
            });
        }
        let r = cached.as_mut().unwrap();
        if r.ratios != ratios {
            r.profiles = create_rgba_texture(&device, 512, 1, &radial_profiles(ratios))?.1;
            r.ratios = ratios;
        }
        let uniforms = Uniforms {
            rect: [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0,
                ctx.bounds.size.height.0,
            ],
            view: [
                ctx.viewport_width as f32,
                ctx.viewport_height as f32,
                f.dpi,
                0.,
            ],
            base: f.base,
            accent: f.accent,
            pink: f.pink,
            cyan: f.cyan,
            blobs: f.blobs.map(|v| {
                [
                    v.center[0],
                    v.center[1],
                    ((v.radius + 4. * v.sigma) * v.scale).max(1.),
                    v.alpha,
                ]
            }),
            halo: f.halo,
            ring: f.ring,
            detail: [
                f.ring_scale,
                f.ring_alpha,
                u8::from(f.dark) as f32,
                f.grain_alpha,
            ],
            backdrop: f.backdrop,
        };
        update_constant_buffer(&context, &r.cb, &uniforms)?;
        draw_quad_pass(
            &context,
            &r.vs,
            &r.ps,
            &r.cb,
            &[Some(r.profiles.clone()), Some(r.grain.clone())],
            &r.common.linear_clamp_sampler,
            &rtv,
            ctx.viewport_width,
            ctx.viewport_height,
            &r.common.blend_alpha,
            &r.common.depth_disabled,
            &r.common.rasterizer_scissor,
            Some(content_mask_to_scissor(
                &ctx.content_mask,
                ctx.viewport_width,
                ctx.viewport_height,
            )),
        );
        Ok(())
    }
}
