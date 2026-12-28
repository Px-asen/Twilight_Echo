//! Native Gaussian circle washes with rounded clipping and source CSS timing.
//! A radial convolution is cached once; each displayed pixel needs two lookups.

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

#[derive(Debug, Clone, Copy)]
pub struct AmbientState {
    pub accent: [f32; 4],
    pub cyan: [f32; 4],
    pub seconds: f32,
    pub scale: f32,
}

#[derive(Debug)]
pub struct AmbientSurface {
    state: Mutex<AmbientState>,
    renderer: Mutex<Option<Renderer>>,
}

impl AmbientSurface {
    pub fn new(state: AmbientState) -> Self {
        Self {
            state: Mutex::new(state),
            renderer: Mutex::new(None),
        }
    }
    pub fn update(&self, state: AmbientState) {
        *self.state.lock() = state;
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    rect: [f32; 4],
    view: [f32; 4],
    radii: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    color_a: [f32; 4],
    color_b: [f32; 4],
}

#[cfg(windows)]
#[derive(Debug)]
struct Renderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    uniforms: ID3D11Buffer,
    profiles: [Option<ID3D11ShaderResourceView>; 2],
}

#[cfg(not(windows))]
#[derive(Debug)]
struct Renderer {
    colors: [[f32; 4]; 2],
    disks: [std::sync::Arc<gpui::RenderImage>; 2],
}

// Gaussian CDF approximation, adequate to substantially finer than the 16-bit
// radial texture. Exact cross-renderer pixel agreement is measured separately.
fn erf(x: f64) -> f64 {
    let sign = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    sign * (1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-x * x).exp())
}

fn blurred_disk(distance: f64, radius: f64, sigma: f64) -> f64 {
    // Integrate horizontal Gaussian mass over the disk's vertical chords.
    let n = 256;
    let step = 2.0 * radius / n as f64;
    let mut mass = 0.0;
    for i in 0..n {
        let y = -radius + (i as f64 + 0.5) * step;
        let half = (radius * radius - y * y).sqrt();
        let denom = sigma * std::f64::consts::SQRT_2;
        let horizontal = 0.5 * (erf((half - distance) / denom) - erf((-half - distance) / denom));
        let vertical =
            (-y * y / (2.0 * sigma * sigma)).exp() / (sigma * (2.0 * std::f64::consts::PI).sqrt());
        mass += horizontal * vertical * step;
    }
    mass.clamp(0.0, 1.0)
}

fn radial_profile(radius: f64, sigma: f64) -> Vec<u8> {
    (0..1024)
        .flat_map(|i| {
            let d = i as f64 / 1023.0 * (radius + 4.0 * sigma);
            let alpha = (blurred_disk(d, radius, sigma) * 65535.0).round() as u16;
            [(alpha >> 8) as u8, alpha as u8, 0, 255]
        })
        .collect()
}

fn drift(seconds: f32, period: f32) -> f32 {
    let phase = seconds.rem_euclid(period) / period;
    let progress = if phase < 0.5 {
        phase * 2.0
    } else {
        (1.0 - phase) * 2.0
    };
    crate::lyric_fx::cubic_bezier(0.42, 0.0, 0.58, 1.0, progress as f64) as f32
}

impl CustomGpuSurface for AmbientSurface {
    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut gpui::Window, b: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        use crate::portable::{disk, paint_disk};
        let s = *self.state.lock();
        let colors = [s.accent, s.cyan];
        let mut cache = self.renderer.lock();
        if cache.as_ref().is_none_or(|r| r.colors != colors) {
            let disks = std::array::from_fn(|i| {
                let profile = radial_profile([170., 150.][i], 54.);
                disk(colors[i], |d| profile[(d * 1023.).round() as usize * 4] as f32 / 255.)
            });
            *cache = Some(Renderer { colors, disks });
        }
        let disks = &cache.as_ref().unwrap().disks;
        let da = drift(s.seconds, 12.);
        let db = drift(s.seconds, 14.);
        paint_disk(w, b, corners, &disks[0], [80. + 34. * da, 40. + 20. * da], 386., 1.);
        paint_disk(w, b, corners, &disks[1], [b.size.width.as_f32() - 70. - 28. * db, b.size.height.as_f32() - 30. - 18. * db], 366., 1.);
    }

    #[cfg(windows)]
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        // GPUI lends these interfaces for this synchronous paint operation.
        let device: ID3D11Device =
            unsafe { clone_borrowed_com(ctx.device) }.context("ambient device")?;
        let context: ID3D11DeviceContext =
            unsafe { clone_borrowed_com(ctx.device_context) }.context("ambient context")?;
        let rtv: ID3D11RenderTargetView =
            unsafe { clone_borrowed_com(ctx.render_target_view) }.context("ambient target")?;
        let mut cache = self.renderer.lock();
        if cache
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device))
        {
            *cache = Some(Renderer {
                device: device.clone(),
                common: CommonPipelineObjects::new(&device)?,
                vs: create_vertex_shader(&device, compiled_shaders::AMBIENT_VS)?,
                ps: create_pixel_shader(&device, compiled_shaders::AMBIENT_PS)?,
                uniforms: create_constant_buffer::<Uniforms>(&device)?,
                profiles: [
                    Some(create_rgba_texture(&device, 1024, 1, &radial_profile(170.0, 54.0))?.1),
                    Some(create_rgba_texture(&device, 1024, 1, &radial_profile(150.0, 54.0))?.1),
                ],
            });
        }
        let r = cache.as_ref().expect("ambient renderer initialized");
        let s = *self.state.lock();
        let width = ctx.bounds.size.width.0 / s.scale;
        let height = ctx.bounds.size.height.0 / s.scale;
        let da = drift(s.seconds, 12.0);
        let db = drift(s.seconds, 14.0);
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
                s.scale,
                0.0,
            ],
            radii: [
                ctx.corner_radii.top_left.0,
                ctx.corner_radii.top_right.0,
                ctx.corner_radii.bottom_right.0,
                ctx.corner_radii.bottom_left.0,
            ],
            a: [80.0 + 34.0 * da, 40.0 + 20.0 * da, 386.0, 0.0],
            b: [
                width - 70.0 - 28.0 * db,
                height - 30.0 - 18.0 * db,
                366.0,
                0.0,
            ],
            color_a: s.accent,
            color_b: s.cyan,
        };
        update_constant_buffer(&context, &r.uniforms, &uniforms)?;
        draw_quad_pass(
            &context,
            &r.vs,
            &r.ps,
            &r.uniforms,
            &r.profiles,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gaussian_disk_matches_center_integral_and_decays() {
        let radius: f64 = 170.0;
        let sigma: f64 = 54.0;
        let expected = 1.0 - (-radius * radius / (2.0 * sigma * sigma)).exp();
        assert!((blurred_disk(0.0, radius, sigma) - expected).abs() < 0.0001);
        let mut last = 1.0;
        for d in 0..400 {
            let value = blurred_disk(d as f64, radius, sigma);
            assert!(value <= last + 1e-10);
            last = value;
        }
        assert!(last < 0.0001);
    }
    #[test]
    fn source_animation_returns_to_origin_at_period_boundary() {
        assert!(drift(0.0, 12.0).abs() < 1e-5);
        assert!((drift(6.0, 12.0) - 1.0).abs() < 1e-5);
        assert!(drift(12.0, 12.0).abs() < 1e-5);
    }
}
