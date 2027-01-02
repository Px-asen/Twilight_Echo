//! Cached cover textures with continuous mip filtering during resize and hover.
#[cfg(windows)]
use crate::dx11::{self, CommonPipelineObjects};
#[cfg(windows)]
use anyhow::{Context, Result};
use gpui::{CustomGpuSurface, RenderImage};
#[cfg(windows)]
use gpui::{Dx11SurfaceContext, ImageId};
#[cfg(windows)]
use parking_lot::Mutex;
use std::sync::Arc;
#[cfg(windows)]
use std::collections::VecDeque;
#[cfg(windows)]
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_GENERATE_MIPS,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
        ID3D11PixelShader, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    },
    Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
};

#[cfg(windows)]
#[derive(Debug)]
struct Texture {
    id: ImageId,
    frame: usize,
    _texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
}
#[cfg(windows)]
#[derive(Debug)]
struct Program {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    textures: VecDeque<Texture>,
}
#[derive(Clone, Debug, Default)]
pub struct CoverMipmapCache(#[cfg(windows)] Arc<Mutex<Option<Program>>>);

#[derive(Clone, Debug)]
pub struct CoverMipmapSurface {
    pub cache: CoverMipmapCache,
    pub image: Arc<RenderImage>,
    pub frame: usize,
    /// Original physical surface clip, before GPUI transforms its paint layer.
    pub source_bounds: [f32; 4],
    /// Physical image bounds, after cover-fit and the optional hover transform.
    pub image_bounds: [f32; 4],
    pub opacity: f32,
    pub sampling: CoverSampling,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum CoverSampling {
    /// Continuous mip blending for scaled and transformed artwork.
    #[default]
    Continuous,
    /// Retain the full mip level when the CSS cover crosses a halving boundary.
    Raster,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    clip: [f32; 4],
    image: [f32; 4],
    viewport_lod: [f32; 4],
    radii: [f32; 4],
    // cos, sin, local clip width, local clip height.
    rotation: [f32; 4],
}

#[cfg(any(windows, test))]
fn cover_lod(width: f32, height: f32, image_bounds: [f32; 4], sampling: CoverSampling) -> f32 {
    // The half-level bias retains detail while linearly blending adjacent mip levels.
    let level = (width.max(1.) / image_bounds[2].max(1.))
        .max(height.max(1.) / image_bounds[3].max(1.))
        .log2();
    let biased = (level - 0.5).max(0.);
    match sampling {
        CoverSampling::Continuous => biased,
        CoverSampling::Raster => biased.max(level.floor()),
    }
}

fn transformed_image(source: [f32; 4], image: [f32; 4], painted: [f32; 4]) -> [f32; 4] {
    let x = painted[2] / source[2].max(f32::EPSILON);
    let y = painted[3] / source[3].max(f32::EPSILON);
    [
        painted[0] + (image[0] - source[0]) * x,
        painted[1] + (image[1] - source[1]) * y,
        image[2] * x,
        image[3] * y,
    ]
}

#[cfg(windows)]
fn texture(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    image: &RenderImage,
    frame: usize,
) -> Result<Texture> {
    let size = image.size(frame);
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    let mut pixels = image.as_bytes(frame).context("cover frame bytes")?.to_vec();
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 0,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        ..Default::default()
    };
    let (mut texture, mut srv) = (None, None);
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture = texture.as_ref().context("cover mip texture")?;
        device.CreateShaderResourceView(texture, None, Some(&mut srv))?;
        context.UpdateSubresource(texture, 0, None, pixels.as_ptr().cast(), width * 4, 0);
        context.GenerateMips(srv.as_ref().context("cover mip view")?);
    }
    Ok(Texture {
        id: image.id,
        frame,
        _texture: texture.unwrap(),
        srv: srv.unwrap(),
    })
}

/// Artwork composited into a transformed sleeve. The device clip remains axis-aligned;
/// coverage, object-fit sampling and corners are evaluated in the jacket's local axes.
#[derive(Debug)]
pub struct RotatedCover {
    pub image: CoverMipmapSurface,
    pub angle_radians: f32,
    pub inner_side: f32,
    pub inner_radius: f32,
}
impl CustomGpuSurface for RotatedCover {
    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut gpui::Window, _: gpui::Bounds<gpui::Pixels>, _: gpui::Corners<gpui::Pixels>) {
        use gpui::{Bounds, Corners, point, px, size};
        let scale = w.scale_factor();
        let side = self.inner_side / scale;
        let [x, y, width, height] = self.image.image_bounds;
        let inherited = w.element_opacity();
        if width <= 0. || height <= 0. || side <= 0. || inherited <= 0. { return; }
        let center = [(x + width * 0.5) / scale, (y + height * 0.5) / scale];
        let (sin, cos) = self.angle_radians.sin_cos();
        let vertices = [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]].map(|[u,v]| [
            center[0] + side * (u * cos - v * sin),
            center[1] + side * (u * sin + v * cos), 1.,
        ]);
        let u = (self.inner_side / width).min(1.);
        let v = (self.inner_side / height).min(1.);
        let uv = Bounds::new(point((1.-u)*0.5, (1.-v)*0.5), size(u,v));
        w.with_element_opacity(Some(self.image.opacity / inherited), |w| {
            if let Err(error) = w.paint_projected_image(vertices, size(px(side), px(side)), uv,
                Corners::all(px(self.inner_radius / scale)), self.image.image.clone(), self.image.frame) {
                tracing::warn!(%error, "rotated cover texture upload failed");
            }
        });
    }
    #[cfg(windows)]
    fn paint_dx11(&self,ctx:&Dx11SurfaceContext)->Result<()> {
        self.image.draw(ctx,Some((self.angle_radians,self.inner_side,self.inner_radius)))
    }
}
impl CustomGpuSurface for CoverMipmapSurface {
    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut gpui::Window, clip: gpui::Bounds<gpui::Pixels>, radii: gpui::Corners<gpui::Pixels>) {
        use gpui::{Bounds, point, px, size};
        let [x, y, width, height] = transformed_image(self.source_bounds, self.image_bounds, [
            clip.origin.x.as_f32(), clip.origin.y.as_f32(), clip.size.width.as_f32(), clip.size.height.as_f32(),
        ]);
        let rect = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        let inherited = w.element_opacity();
        if inherited <= 0. { return; }
        w.with_element_opacity(Some(self.opacity / inherited), |w| {
            if let Err(error) = w.paint_image_subpixel(clip, rect, radii, self.image.clone(), self.frame, false) {
                tracing::warn!(%error, "cover texture upload failed");
            }
        });
    }
    #[cfg(windows)]
    fn paint_dx11(&self,ctx:&Dx11SurfaceContext)->Result<()> { self.draw(ctx,None) }
}
#[cfg(windows)]
impl CoverMipmapSurface {
    fn draw(&self, ctx: &Dx11SurfaceContext, rotated: Option<(f32,f32,f32)>) -> Result<()> {
        let device: ID3D11Device =
            unsafe { dx11::clone_borrowed_com(ctx.device) }.context("cover device")?;
        let context: ID3D11DeviceContext =
            unsafe { dx11::clone_borrowed_com(ctx.device_context) }.context("cover context")?;
        let target =
            unsafe { dx11::clone_borrowed_com(ctx.render_target_view) }.context("cover target")?;
        let mut holder = self.cache.0.lock();
        if holder
            .as_ref()
            .is_none_or(|p| !dx11::same_com_device(&p.device, ctx.device))
        {
            *holder = Some(Program {
                device: device.clone(),
                common: CommonPipelineObjects::new(&device)?,
                vs: dx11::create_vertex_shader(&device, dx11::compiled_shaders::COVER_MIPMAP_VS)?,
                ps: dx11::create_pixel_shader(&device, dx11::compiled_shaders::COVER_MIPMAP_PS)?,
                cb: dx11::create_constant_buffer::<Params>(&device)?,
                textures: VecDeque::new(),
            });
        }
        let program = holder.as_mut().unwrap();
        // A few recent frames bound animated-image memory while retaining ordinary cover reuse.
        let image = if let Some(index) = program
            .textures
            .iter()
            .position(|t| t.id == self.image.id && t.frame == self.frame)
        {
            program.textures.remove(index).unwrap()
        } else {
            texture(&device, &context, &self.image, self.frame)?
        };
        let srv = image.srv.clone();
        program.textures.push_back(image);
        while program.textures.len() > 4 {
            program.textures.pop_front();
        }
        let dimensions = self.image.size(self.frame);
        let clip = [
            ctx.bounds.origin.x.0,
            ctx.bounds.origin.y.0,
            ctx.bounds.size.width.0,
            ctx.bounds.size.height.0,
        ];
        let image_bounds = transformed_image(self.source_bounds, self.image_bounds, clip);
        let (rotation,radii)=if let Some((angle,side,r))=rotated {
            let scale=clip[2]/self.source_bounds[2].max(1.);
            let (sin,cos)=angle.sin_cos();
            ([cos,sin,side*scale,side*scale],[r*scale;4])
        } else {
            ([1.,0.,clip[2],clip[3]],[
                ctx.corner_radii.top_left.0,ctx.corner_radii.top_right.0,
                ctx.corner_radii.bottom_right.0,ctx.corner_radii.bottom_left.0])
        };
        dx11::update_constant_buffer(
            &context,
            &program.cb,
            &Params {
                clip,
                image: image_bounds,
                viewport_lod: [
                    ctx.viewport_width as f32,
                    ctx.viewport_height as f32,
                    cover_lod(
                        dimensions.width.0 as f32,
                        dimensions.height.0 as f32,
                        image_bounds,
                        self.sampling,
                    ),
                    self.opacity,
                ],
                rotation, radii,
            },
        )?;
        let clip = dx11::content_mask_to_scissor(
            &ctx.content_mask,
            ctx.viewport_width,
            ctx.viewport_height,
        );
        dx11::draw_quad_pass(
            &context,
            &program.vs,
            &program.ps,
            &program.cb,
            &[Some(srv)],
            &program.common.linear_clamp_sampler,
            &target,
            ctx.viewport_width,
            ctx.viewport_height,
            &program.common.blend_alpha,
            &program.common.depth_disabled,
            &program.common.rasterizer_scissor,
            Some(clip),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use gpui::{Bounds, ContentMask, Corners, ScaledPixels, point, size};
    #[cfg(windows)]
    use image::{Frame, Rgba, RgbaImage};
    #[cfg(windows)]
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
    #[cfg(windows)]
    use windows_core::Interface;

    #[test]
    fn raster_covers_blend_above_the_last_full_resolution_halving() {
        let level = |side, sampling| cover_lod(640., 640., [0., 0., side, side], sampling);
        assert_eq!(level(640., CoverSampling::Raster), 0.);
        assert!((level(168., CoverSampling::Raster) - 1.43).abs() < 0.01);
        assert_eq!(level(160., CoverSampling::Raster), 2.);
        assert_eq!(level(132., CoverSampling::Raster), 2.);
        assert_eq!(level(120., CoverSampling::Raster), 2.);
        assert!(level(132., CoverSampling::Continuous) < 2.);
    }

    #[cfg(windows)]
    #[test]
    fn gpu_mips_preserve_transparent_edges_and_switch_animation_frames() {
        let gpu = dx11::Dx11Context::new_headless().unwrap();
        // RenderImage bytes are BGRA: opaque red alternates with invisible green.
        let first = RgbaImage::from_fn(64, 64, |x, _| {
            if x % 2 == 0 {
                Rgba([0, 0, 255, 255])
            } else {
                Rgba([0, 255, 0, 0])
            }
        });
        let second = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 255]));
        let image = Arc::new(RenderImage::new(vec![
            Frame::new(first),
            Frame::new(second),
        ]));
        let mut target = None;
        let target = dx11::OffscreenTarget::ensure(
            &mut target,
            &gpu.device,
            16,
            16,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )
        .unwrap();
        let bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(ScaledPixels(16.), ScaledPixels(16.)),
        );
        let ctx = Dx11SurfaceContext {
            device: gpu.device.as_raw(),
            device_context: gpu.context.as_raw(),
            render_target_view: target.rtv.as_raw(),
            depth_stencil_view: std::ptr::null_mut(),
            backdrop_srv: std::ptr::null_mut(),
            backdrop_texture: std::ptr::null_mut(),
            backdrop_frame_id: 0,
            viewport_width: 16,
            viewport_height: 16,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::default(),
            depth: 0.,
        };
        let mut surface = CoverMipmapSurface {
            cache: Default::default(),
            image,
            frame: 0,
            source_bounds: [0., 0., 16., 16.],
            image_bounds: [0., 0., 16., 16.],
            opacity: 1.,
            sampling: CoverSampling::Continuous,
        };
        for (frame, expected) in [
            (0, [128_i16, 0, 0, 128]),
            (1, [0, 0, 255, 255]),
            (0, [128, 0, 0, 128]),
        ] {
            surface.frame = frame;
            unsafe {
                gpu.context
                    .ClearRenderTargetView(&target.rtv, &[0., 0., 0., 0.]);
            }
            surface.paint_dx11(&ctx).unwrap();
            let actual = gpu.readback_rgba(&target.texture).unwrap();
            for pixel in actual.pixels() {
                for c in 0..4 {
                    assert!(
                        (i16::from(pixel[c]) - expected[c]).abs() <= 1,
                        "frame {frame}: {pixel:?}"
                    );
                }
            }
        }
        assert_eq!(surface.cache.0.lock().as_ref().unwrap().textures.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn gpu_surface_layer_translation_and_scale_keep_image_coordinates() {
        let gpu = dx11::Dx11Context::new_headless().unwrap();
        let pixels =
            RgbaImage::from_fn(64, 64, |x, y| Rgba([(x * 4) as u8, (y * 4) as u8, 64, 255]));
        let image = Arc::new(RenderImage::new(vec![Frame::new(pixels)]));
        let mut holder = None;
        let target = dx11::OffscreenTarget::ensure(
            &mut holder,
            &gpu.device,
            32,
            32,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )
        .unwrap();
        let viewport = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(ScaledPixels(32.), ScaledPixels(32.)),
        );
        let mut ctx = Dx11SurfaceContext {
            device: gpu.device.as_raw(),
            device_context: gpu.context.as_raw(),
            render_target_view: target.rtv.as_raw(),
            depth_stencil_view: std::ptr::null_mut(),
            backdrop_srv: std::ptr::null_mut(),
            backdrop_texture: std::ptr::null_mut(),
            backdrop_frame_id: 0,
            viewport_width: 32,
            viewport_height: 32,
            bounds: viewport,
            content_mask: ContentMask { bounds: viewport },
            corner_radii: Corners::default(),
            depth: 0.,
        };
        let mut surface = CoverMipmapSurface {
            cache: Default::default(),
            image,
            frame: 0,
            source_bounds: [0., 0., 32., 32.],
            image_bounds: [0., 0., 32., 32.],
            opacity: 1.,
            sampling: CoverSampling::Continuous,
        };
        for (painted, source) in [
            ([5., 7., 16., 16.], [0., 0., 32., 32.]),
            ([3., 4., 24., 24.], [31., 18., 48., 48.]),
        ] {
            ctx.bounds = Bounds::new(
                point(ScaledPixels(painted[0]), ScaledPixels(painted[1])),
                size(ScaledPixels(painted[2]), ScaledPixels(painted[3])),
            );
            surface.source_bounds = painted;
            surface.image_bounds = painted;
            unsafe {
                gpu.context
                    .ClearRenderTargetView(&target.rtv, &[0., 0., 0., 0.]);
            }
            surface.paint_dx11(&ctx).unwrap();
            let direct = gpu.readback_rgba(&target.texture).unwrap();
            surface.source_bounds = source;
            surface.image_bounds = source;
            unsafe {
                gpu.context
                    .ClearRenderTargetView(&target.rtv, &[0., 0., 0., 0.]);
            }
            surface.paint_dx11(&ctx).unwrap();
            let transformed = gpu.readback_rgba(&target.texture).unwrap();
            assert_eq!(
                direct.as_raw(),
                transformed.as_raw(),
                "surface mapping {source:?} -> {painted:?}"
            );
            assert!(transformed.pixels().any(|p| p[3] == 255));
            assert_eq!(transformed.get_pixel(0, 0).0, [0, 0, 0, 0]);
        }
        ctx.bounds = viewport;
        surface.source_bounds = [0., 0., 32., 32.];
        surface.image_bounds = [8., 8., 16., 16.];
        unsafe {
            gpu.context
                .ClearRenderTargetView(&target.rtv, &[0., 0., 0., 0.]);
        }
        surface.paint_dx11(&ctx).unwrap();
        let contained = gpu.readback_rgba(&target.texture).unwrap();
        assert_eq!(contained.get_pixel(4, 16).0, [0, 0, 0, 0]);
        assert_eq!(contained.get_pixel(16, 4).0, [0, 0, 0, 0]);
        assert_eq!(contained.get_pixel(16, 16).0[3], 255);

        // A rotated image does not pivot around the rounded axis-aligned shadow
        // bounds. Its object-fit center and inner clipping edges move together.
        ctx.bounds=viewport;
        surface.source_bounds=[0.,0.,32.,32.];
        surface.image_bounds=[10.,6.,16.,16.];
        let sleeve=RotatedCover{image:surface,angle_radians:std::f32::consts::FRAC_PI_2,inner_side:16.,inner_radius:1.};
        unsafe {gpu.context.ClearRenderTargetView(&target.rtv,&[0.,0.,0.,0.]);}
        sleeve.paint_dx11(&ctx).unwrap();
        let rendered=gpu.readback_rgba(&target.texture).unwrap();
        assert_eq!(rendered.get_pixel(8,14)[3],0);
        assert_eq!(rendered.get_pixel(24,14)[3],255);
        assert!(rendered.get_pixel(18,9)[2] < rendered.get_pixel(18,19)[2]);
        assert!(rendered.get_pixel(12,14)[1] > rendered.get_pixel(23,14)[1]);
    }
}
