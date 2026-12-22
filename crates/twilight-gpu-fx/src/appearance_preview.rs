//! Cached native UI planes. Camera motion changes projection constants, never UI layout.
#[cfg(windows)]
use crate::dx11::{self, CommonPipelineObjects, UploadedTexture};
#[cfg(windows)]
use anyhow::{Context, Result};
use gpui::CustomGpuSurface;
#[cfg(windows)]
use gpui::{ContentMask, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::Graphics::{
    Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11VertexShader,
    },
    Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
};

#[derive(Clone, Debug)]
pub struct PreviewPlane {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    pub depth: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub spacing: f32,
    pub center: [f32; 2],
}

impl PreviewCamera {
    /// Homogeneous projection in logical preview pixels. Input coordinates are
    /// measured from the center of the unscaled native scene.
    pub fn matrix(self, depth: f32, scale: f32, center: [f32; 2]) -> [[f32; 3]; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let z = depth * self.spacing;
        let distance = 2400.;
        let lift = if depth <= 1. {
            0.15 * self.spacing
        } else {
            -0.3 * self.spacing
        };
        let s = scale * self.zoom * distance;
        let [x, y] = [center[0] + self.center[0], center[1] + self.center[1]];
        let [g, h, i] = [cp * sy, -sp, distance - cp * cy * z - sp * lift];
        [
            [s * cy + x * g, x * h, s * sy * z + x * i],
            [
                s * sp * sy + y * g,
                s * cp + y * h,
                s * (cp * lift - sp * cy * z) + y * i,
            ],
            [g, h, i],
        ]
    }

    pub fn project(self, xy: [f32; 2], depth: f32, scale: f32, center: [f32; 2]) -> [f32; 2] {
        apply_matrix(self.matrix(depth, scale, center), xy)
    }

    pub fn unproject(
        self,
        xy: [f32; 2],
        depth: f32,
        scale: f32,
        center: [f32; 2],
    ) -> Option<[f32; 2]> {
        inverse(self.matrix(depth, scale, center)).map(|m| apply_matrix(m, xy))
    }
}

fn apply_matrix(m: [[f32; 3]; 3], p: [f32; 2]) -> [f32; 2] {
    let z = m[2][0] * p[0] + m[2][1] * p[1] + m[2][2];
    [
        (m[0][0] * p[0] + m[0][1] * p[1] + m[0][2]) / z,
        (m[1][0] * p[0] + m[1][1] * p[1] + m[1][2]) / z,
    ]
}

fn inverse(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if determinant.abs() < 1e-6 {
        return None;
    }
    let k = 1. / determinant;
    Some([
        [
            (e * i - f * h) * k,
            (c * h - b * i) * k,
            (b * f - c * e) * k,
        ],
        [
            (f * g - d * i) * k,
            (a * i - c * g) * k,
            (c * d - a * f) * k,
        ],
        [
            (d * h - e * g) * k,
            (b * g - a * h) * k,
            (a * e - b * d) * k,
        ],
    ])
}

#[cfg(windows)]
#[derive(Debug)]
struct Program {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    textures: Vec<Option<UploadedTexture>>,
    revision: u64,
}

#[cfg(not(windows))]
#[derive(Debug)]
struct Program {
    revision: u64,
    textures: Vec<Option<Arc<gpui::RenderImage>>>,
}

#[derive(Clone, Default, Debug)]
pub struct PreviewGpuCache(Arc<Mutex<Option<Program>>>);

#[derive(Clone, Debug)]
pub struct PreviewSurface {
    pub cache: PreviewGpuCache,
    pub revision: u64,
    pub planes: Arc<[PreviewPlane]>,
    pub camera: PreviewCamera,
    pub logical_size: [f32; 2],
    /// Outer clip in source texture pixels; the exploded 3D planes use zero.
    pub corner_radius: f32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    inverse_x: [f32; 4],
    inverse_y: [f32; 4],
    inverse_z: [f32; 4],
    scene: [f32; 4],
}

impl CustomGpuSurface for PreviewSurface {
    fn needs_backdrop(&self) -> bool {
        false
    }
    fn is_optional(&self) -> bool {
        false
    }
    #[cfg(not(windows))]
    fn paint_gpui(&self, w: &mut gpui::Window, b: gpui::Bounds<gpui::Pixels>, _: gpui::Corners<gpui::Pixels>) {
        use gpui::{Bounds, point, px};
        let Some(first) = self.planes.first() else { return };
        let mut holder = self.cache.0.lock();
        if holder.as_ref().is_none_or(|p| p.revision != self.revision || p.textures.len() != self.planes.len()) {
            let textures = self.planes.iter().map(|p| image::RgbaImage::from_raw(p.width, p.height, p.pixels.to_vec()).map(crate::portable::texture)).collect();
            *holder = Some(Program { revision: self.revision, textures });
        }
        let scale = (b.size.width.as_f32() / first.width.max(1) as f32).min(b.size.height.as_f32() / first.height.max(1) as f32);
        let center = [b.center().x.as_f32(), b.center().y.as_f32()];
        let density = b.size.width.as_f32() / self.logical_size[0].max(1.);
        let camera = PreviewCamera { center: self.camera.center.map(|v| v * density), ..self.camera };
        for (plane, image) in self.planes.iter().zip(&holder.as_ref().unwrap().textures) {
            let Some(image) = image else {continue};
            let project = |x, y| {
                let [x,y] = camera.project([x,y], plane.depth, scale, center);
                point(px(x), px(y))
            };
            let (x, y) = (plane.width as f32 * 0.5, plane.height as f32 * 0.5);
            let rect = Bounds::from_corners(project(-x, -y), project(x, y));
            w.with_element_opacity(Some(plane.opacity), |w| {
                if let Err(error) = w.paint_image_subpixel(rect, rect, px(self.corner_radius * scale).into(), image.clone(), 0, false) {
                    tracing::warn!(%error, "preview texture upload failed");
                }
            });
        }
    }
    #[cfg(windows)]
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
        let (device, context, target) = unsafe {
            (
                dx11::clone_borrowed_com::<ID3D11Device>(ctx.device).context("preview device")?,
                dx11::clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context)
                    .context("preview context")?,
                dx11::clone_borrowed_com(ctx.render_target_view).context("preview target")?,
            )
        };
        let mut holder = self.cache.0.lock();
        if holder
            .as_ref()
            .is_none_or(|p| !dx11::same_com_device(&p.device, ctx.device))
        {
            *holder = Some(Program {
                device: device.clone(),
                common: CommonPipelineObjects::new(&device)?,
                vs: dx11::create_vertex_shader(
                    &device,
                    dx11::compiled_shaders::LYRIC_FULLSCREEN_VS,
                )?,
                ps: dx11::create_pixel_shader(
                    &device,
                    dx11::compiled_shaders::APPEARANCE_PREVIEW_PS,
                )?,
                cb: dx11::create_constant_buffer::<Params>(&device)?,
                textures: Vec::new(),
                revision: u64::MAX,
            });
        }
        let program = holder.as_mut().unwrap();
        let changed =
            program.revision != self.revision || program.textures.len() != self.planes.len();
        program.textures.resize_with(self.planes.len(), || None);
        let b = ctx.bounds;
        let density = b.size.width.0 / self.logical_size[0].max(1.);
        let scene_width = self.planes.first().map_or(1., |p| p.width as f32);
        let scene_height = self.planes.first().map_or(1., |p| p.height as f32);
        let scale = (b.size.width.0 / scene_width).min(b.size.height.0 / scene_height);
        let center = [
            b.origin.x.0 + b.size.width.0 * 0.5,
            b.origin.y.0 + b.size.height.0 * 0.5,
        ];
        let camera = PreviewCamera {
            center: [
                self.camera.center[0] * density,
                self.camera.center[1] * density,
            ],
            ..self.camera
        };
        for (index, plane) in self.planes.iter().enumerate() {
            if changed || program.textures[index].is_none() {
                UploadedTexture::upload(
                    &mut program.textures[index],
                    &device,
                    &context,
                    plane.width,
                    plane.height,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    &plane.pixels,
                    plane.width * 4,
                )?;
            }
            let inv = inverse(camera.matrix(plane.depth, scale, center))
                .context("singular preview projection")?;
            let padded = |v: [f32; 3]| [v[0], v[1], v[2], 0.];
            let params = Params {
                inverse_x: padded(inv[0]),
                inverse_y: padded(inv[1]),
                inverse_z: padded(inv[2]),
                scene: [plane.width as f32, plane.height as f32, plane.opacity, self.corner_radius],
            };
            dx11::update_constant_buffer(&context, &program.cb, &params)?;
            dx11::draw_quad_pass(
                &context,
                &program.vs,
                &program.ps,
                &program.cb,
                &[Some(program.textures[index].as_ref().unwrap().srv.clone())],
                &program.common.linear_clamp_sampler,
                &target,
                w,
                h,
                &program.common.blend_alpha,
                &program.common.depth_disabled,
                &program.common.rasterizer_scissor,
                Some(clip),
            );
        }
        program.revision = self.revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elevated_sheet_uses_editor_perspective_and_source_lift() {
        let c = PreviewCamera {
            yaw: 32.,
            pitch: -18.,
            spacing: 56.,
            zoom: 1.42,
            center: [0., 0.],
        };
        // Reference rectangle point projected by the original editor's rotateX/rotateY/2400px equation.
        let p = [100., -60.];
        let x = 100f64;
        let y = -60f64 - 0.3 * 56.;
        let z = 4. * 56.;
        let (sy, cy) = 32f64.to_radians().sin_cos();
        let (sp, cp) = (-18f64).to_radians().sin_cos();
        let xx = cy * x + sy * z;
        let zz = cy * z - sy * x;
        let yy = cp * y - sp * zz;
        let k = 1.42 / (1. - (sp * y + cp * zz) / 2400.);
        let screen = c.project(p, 4., 1., [0., 0.]);
        assert!(
            (screen[0] - (xx * k) as f32).abs() < 0.001
                && (screen[1] - (yy * k) as f32).abs() < 0.001
        );
        let back = c.unproject(screen, 4., 1., [0., 0.]).unwrap();
        assert!((back[0] - p[0]).abs() < 0.001 && (back[1] - p[1]).abs() < 0.001);
    }
    #[test]
    fn perspective_hit_geometry_round_trips_camera_extremes() {
        for yaw in [-60., 0., 60.] {
            for pitch in [-30., 0., 30.] {
                for zoom in [0.35, 1., 4.] {
                    let camera = PreviewCamera {
                        yaw,
                        pitch,
                        zoom,
                        spacing: 80.,
                        center: [12., -8.],
                    };
                    for depth in [-2., 0., 3.] {
                        for point in [[-632., -364.], [0., 0.], [632., 364.]] {
                            let screen = camera.project(point, depth, 0.65, [450., 280.]);
                            let recovered =
                                camera.unproject(screen, depth, 0.65, [450., 280.]).unwrap();
                            assert!((recovered[0] - point[0]).abs() < 0.003);
                            assert!((recovered[1] - point[1]).abs() < 0.003);
                        }
                    }
                }
            }
        }
    }
}
