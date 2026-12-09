use super::{
    ArchiveFrame, ArchiveTone, CaseAsset,
    asset::{Mesh, Vertex},
};
use crate::dx11::{self, CommonPipelineObjects, OffscreenTarget, UploadedTexture};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use gpui::{ContentMask, CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc};
use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*};
use windows_core::s;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    view_projection: [[f32; 4]; 4],
    light_projection: [[f32; 4]; 4],
    inverse_projection: [[f32; 4]; 4],
    camera: [f32; 4],
    background: [f32; 4],
    light: [f32; 4],
    floor: [f32; 4],
    material: [f32; 4],
    physical: [f32; 4],
    optical: [f32; 4],
    viewport: [f32; 4],
    region: [f32; 4],
    settings: [f32; 4],
    selected_origin: [f32; 4],
    spot_position: [f32; 4],
    spot_target: [f32; 4],
    camera_forward: [f32; 4],
    row_column: [f32; 4],
    row_settings: [f32; 4],
    row_options: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceData {
    pose: [f32; 4],
    atlas: [f32; 4],
    orientation: [f32; 4],
}
impl InstanceData {
    fn from_instance(i: &super::scene::Instance, atlas: [f32; 4]) -> Self {
        Self {
            pose: [i.position[0], i.position[1], i.position[2], i.rotation],
            atlas,
            orientation: [i.yaw, i.extent, 0., 0.],
        }
    }
}
#[derive(Debug)]
struct GpuMesh {
    vertices: ID3D11Buffer,
    indices: ID3D11Buffer,
    count: u32,
    material: usize,
}
#[derive(Debug)]
struct DepthTarget {
    width: u32,
    height: u32,
    _texture: ID3D11Texture2D,
    dsv: ID3D11DepthStencilView,
    srv: ID3D11ShaderResourceView,
}
/// Three renders the opaque scene at transmission resolution with four samples,
/// then resolves it before generating the roughness-selected mip pyramid.
#[derive(Clone, Debug)]
struct TransmissionTarget {
    width: u32,
    height: u32,
    texture: ID3D11Texture2D,
    multisampled: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    _depth: ID3D11Texture2D,
    dsv: ID3D11DepthStencilView,
    srv: ID3D11ShaderResourceView,
}
impl TransmissionTarget {
    fn ensure<'a>(
        slot: &'a mut Option<Self>,
        device: &ID3D11Device,
        width: u32,
        height: u32,
    ) -> Result<&'a Self> {
        if slot
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height)
        {
            for format in [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_D32_FLOAT] {
                let levels = unsafe { device.CheckMultisampleQualityLevels(format, 4)? };
                anyhow::ensure!(
                    levels > 0,
                    "莱茵透射需要四重采样：显卡不支持格式 {format:?}"
                );
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 0,
                ArraySize: 1,
                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            };
            let multisampled_desc = D3D11_TEXTURE2D_DESC {
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 4,
                    Quality: 0,
                },
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                MiscFlags: 0,
                ..desc
            };
            let depth_desc = D3D11_TEXTURE2D_DESC {
                Format: DXGI_FORMAT_D32_FLOAT,
                BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
                ..multisampled_desc
            };
            let (mut texture, mut srv) = (None, None);
            let (mut multisampled, mut rtv, mut depth, mut dsv) = (None, None, None, None);
            // SAFETY: The multisampled color and depth agree on dimensions and
            // sample layout. The resolve texture has the same typed color format.
            unsafe {
                device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.as_ref().context("莱茵透射纹理")?;
                device.CreateShaderResourceView(texture, None, Some(&mut srv))?;
                device.CreateTexture2D(&multisampled_desc, None, Some(&mut multisampled))?;
                device.CreateRenderTargetView(
                    multisampled.as_ref().context("莱茵透射多重采样纹理")?,
                    None,
                    Some(&mut rtv),
                )?;
                device.CreateTexture2D(&depth_desc, None, Some(&mut depth))?;
                device.CreateDepthStencilView(
                    depth.as_ref().context("莱茵透射深度纹理")?,
                    None,
                    Some(&mut dsv),
                )?;
            }
            *slot = Some(Self {
                width,
                height,
                texture: texture.unwrap(),
                multisampled: multisampled.unwrap(),
                rtv: rtv.context("莱茵透射目标")?,
                _depth: depth.unwrap(),
                dsv: dsv.context("莱茵透射深度视图")?,
                srv: srv.context("莱茵透射采样")?,
            });
        }
        Ok(slot.as_ref().unwrap())
    }

    fn resolve(&self, ctx: &ID3D11DeviceContext) {
        // SAFETY: Both color textures have matching dimensions and typed float
        // formats; the four-sample output is unbound before resolving mip zero.
        unsafe {
            ctx.OMSetRenderTargets(None, None);
            ctx.ResolveSubresource(
                &self.texture,
                0,
                &self.multisampled,
                0,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
            );
            ctx.GenerateMips(&self.srv);
        }
    }
}
impl DepthTarget {
    fn ensure(
        slot: &mut Option<Self>,
        device: &ID3D11Device,
        width: u32,
        height: u32,
    ) -> Result<()> {
        if slot
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height)
        {
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R32_TYPELESS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_DEPTH_STENCIL.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut texture = None;
        let mut dsv = None;
        let mut srv = None;
        let dsv_desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_DEPTH_STENCIL_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_DSV { MipSlice: 0 },
            },
            ..Default::default()
        };
        let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT,
            ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                },
            },
        };
        // SAFETY: descriptors agree on dimensions, format family and bind flags.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.as_ref().context("莱茵深度纹理")?;
            device.CreateDepthStencilView(texture, Some(&dsv_desc), Some(&mut dsv))?;
            device.CreateShaderResourceView(texture, Some(&srv_desc), Some(&mut srv))?;
        }
        *slot = Some(Self {
            width,
            height,
            _texture: texture.unwrap(),
            dsv: dsv.context("莱茵深度视图")?,
            srv: srv.context("莱茵深度采样")?,
        });
        Ok(())
    }
}
#[derive(Debug)]
struct AtlasPage {
    keys: Vec<(String, u64)>,
    texture: Option<UploadedTexture>,
}

/// The renderer uses GPUI's D3D11 device. Headless capture uses the exact same
/// indexed mesh, depth, transmission, shadow and post-processing passes.
#[derive(Debug)]
pub struct Dx11ArchiveRenderer {
    device: ID3D11Device,
    asset: Arc<CaseAsset>,
    common: CommonPipelineObjects,
    mesh_vs: ID3D11VertexShader,
    mesh_ps: ID3D11PixelShader,
    shadow_vs: ID3D11VertexShader,
    shadow_ps: ID3D11PixelShader,
    quad_vs: ID3D11VertexShader,
    present_ps: ID3D11PixelShader,
    ao_ps: ID3D11PixelShader,
    smaa_edges_ps: ID3D11PixelShader,
    smaa_weights_ps: ID3D11PixelShader,
    smaa_blend_ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    cb: ID3D11Buffer,
    instances: ID3D11Buffer,
    meshes: Vec<GpuMesh>,
    paper: GpuMesh,
    floor: GpuMesh,
    stars: GpuMesh,
    read_only_depth: ID3D11DepthStencilState,
    depth_state: ID3D11DepthStencilState,
    raster: ID3D11RasterizerState,
    transmission_raster: ID3D11RasterizerState,
    sampler: ID3D11SamplerState,
    point_sampler: ID3D11SamplerState,
    anisotropy: u32,
    color: Option<OffscreenTarget>,
    transmission: Option<TransmissionTarget>,
    shadow: Option<OffscreenTarget>,
    depth: Option<DepthTarget>,
    shadow_depth: Option<DepthTarget>,
    atlas: Vec<AtlasPage>,
    prints: HashMap<String, PrintTextures>,
    ao: Option<OffscreenTarget>,
    post: Option<OffscreenTarget>,
    edges: Option<OffscreenTarget>,
    weights: Option<OffscreenTarget>,
    smaa_area: Option<UploadedTexture>,
    smaa_search: Option<UploadedTexture>,
    environment: Option<UploadedTexture>,
    dfg: Option<UploadedTexture>,
    ltc: [Option<UploadedTexture>; 2],
}
#[derive(Default, Debug)]
struct PrintTextures {
    ready_since: f32,
    key: Option<(u64, u64)>,
    actual: Option<UploadedTexture>,
    jacket: Option<UploadedTexture>,
}
impl Dx11ArchiveRenderer {
    pub fn new(device: &ID3D11Device, asset: Arc<CaseAsset>) -> Result<Self> {
        use dx11::compiled_shaders::*;
        let layout_desc = [
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("POSITION"),
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                ..Default::default()
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("NORMAL"),
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 12,
                ..Default::default()
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("TEXCOORD"),
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 24,
                ..Default::default()
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("INSTANCE"),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 1,
                AlignedByteOffset: 0,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("INSTANCE"),
                SemanticIndex: 1,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 1,
                AlignedByteOffset: 16,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("INSTANCE"),
                SemanticIndex: 2,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 1,
                AlignedByteOffset: 32,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
            },
        ];
        let mut layout = None;
        let mut depth_state = None;
        let mut read_only_depth = None;
        let mut raster = None;
        let mut transmission_raster = None;
        let mut sampler = None;
        let mut point_sampler = None;
        // SAFETY: Shader signatures and the tightly packed Pod vertex layouts match.
        unsafe {
            device.CreateInputLayout(&layout_desc, RHINE_MESH_VS, Some(&mut layout))?;
            device.CreateDepthStencilState(
                &D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL,
                    DepthFunc: D3D11_COMPARISON_LESS_EQUAL,
                    ..Default::default()
                },
                Some(&mut depth_state),
            )?;
            device.CreateDepthStencilState(
                &D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
                    DepthFunc: D3D11_COMPARISON_LESS_EQUAL,
                    ..Default::default()
                },
                Some(&mut read_only_depth),
            )?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_BACK,
                    FrontCounterClockwise: true.into(),
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_BACK,
                    FrontCounterClockwise: true.into(),
                    DepthClipEnable: true.into(),
                    MultisampleEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut transmission_raster),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_ANISOTROPIC,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxAnisotropy: 16,
                    ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut point_sampler),
            )?;
        }
        let meshes = asset
            .meshes
            .iter()
            .map(|m| upload_mesh(device, m))
            .collect::<Result<Vec<_>>>()?;
        let paper = upload_mesh(device, &paper_mesh())?;
        let floor = upload_mesh(device, &floor_mesh())?;
        Ok(Self {
            device: device.clone(),
            asset,
            common: CommonPipelineObjects::new(device)?,
            mesh_vs: dx11::create_vertex_shader(device, RHINE_MESH_VS)?,
            mesh_ps: dx11::create_pixel_shader(device, RHINE_MESH_PS)?,
            shadow_vs: dx11::create_vertex_shader(device, RHINE_SHADOW_VS)?,
            shadow_ps: dx11::create_pixel_shader(device, RHINE_SHADOW_PS)?,
            quad_vs: dx11::create_vertex_shader(device, RHINE_QUAD_VS)?,
            present_ps: dx11::create_pixel_shader(device, RHINE_PRESENT_PS)?,
            ao_ps: dx11::create_pixel_shader(device, RHINE_AO_PS)?,
            smaa_edges_ps: dx11::create_pixel_shader(device, RHINE_SMAA_EDGES_PS)?,
            smaa_weights_ps: dx11::create_pixel_shader(device, RHINE_SMAA_WEIGHTS_PS)?,
            smaa_blend_ps: dx11::create_pixel_shader(device, RHINE_SMAA_BLEND_PS)?,
            layout: layout.context("莱茵顶点布局")?,
            cb: dx11::create_constant_buffer::<Params>(device)?,
            instances: dynamic_buffer(device, 1024 * std::mem::size_of::<InstanceData>())?,
            meshes,
            paper,
            floor,
            stars: upload_mesh(device, &star_mesh())?,
            read_only_depth: read_only_depth.context("莱茵星空深度状态")?,
            depth_state: depth_state.context("莱茵深度状态")?,
            raster: raster.context("莱茵剔除状态")?,
            transmission_raster: transmission_raster.context("莱茵透射多重采样状态")?,
            sampler: sampler.context("莱茵采样状态")?,
            point_sampler: point_sampler.context("莱茵查找表采样")?,
            anisotropy: 16,
            color: None,
            transmission: None,
            shadow: None,
            depth: None,
            shadow_depth: None,
            atlas: Vec::new(),
            prints: HashMap::new(),
            ao: None,
            post: None,
            edges: None,
            weights: None,
            smaa_area: None,
            smaa_search: None,
            environment: None,
            dfg: None,
            ltc: [None, None],
        })
    }

    pub fn render_image(
        &mut self,
        context: &ID3D11DeviceContext,
        frame: &ArchiveFrame,
        width: u32,
        height: u32,
    ) -> Result<image::RgbaImage> {
        let mut output = None;
        let out = OffscreenTarget::ensure(
            &mut output,
            &self.device,
            width,
            height,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )?
        .clone();
        self.render(
            context,
            frame,
            &out.rtv,
            width,
            height,
            [0., 0., width as f32, height as f32],
            None,
        )?;
        dx11::readback_texture_rgba(&self.device, context, &out.texture)
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        ctx: &ID3D11DeviceContext,
        frame: &ArchiveFrame,
        target: &ID3D11RenderTargetView,
        target_w: u32,
        target_h: u32,
        region: [f32; 4],
        clip: Option<windows::Win32::Foundation::RECT>,
    ) -> Result<()> {
        let device_ratio = (region[3] / frame.logical_size[1].max(1.)).max(0.25);
        let ratio = ((frame.quality.scale / 100.)
            * (frame.quality.pixel_ratio / device_ratio).min(1.))
        .clamp(0.5, 2.)
        .min((8_294_400. / (region[2] * region[3]).max(1.)).sqrt());
        let w = (region[2] * ratio).round().clamp(1., 8192.) as u32;
        let h = (region[3] * ratio).round().clamp(1., 8192.) as u32;
        let ss = frame.quality.shadow_size.clamp(256, 4096);
        if self.environment.is_none() {
            UploadedTexture::upload(
                &mut self.environment,
                &self.device,
                ctx,
                768,
                1024,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                include_bytes!("../../shaders/rhine_environment/room-pmrem.rgba16f"),
                768 * 8,
            )?;
            UploadedTexture::upload(
                &mut self.dfg,
                &self.device,
                ctx,
                16,
                16,
                DXGI_FORMAT_R16G16_FLOAT,
                include_bytes!("../../shaders/rhine_environment/dfg.rg16f"),
                16 * 4,
            )?;
            for (slot, bytes) in self.ltc.iter_mut().zip([
                include_bytes!("../../shaders/rhine_environment/ltc-1.rgba32f"),
                include_bytes!("../../shaders/rhine_environment/ltc-2.rgba32f"),
            ]) {
                UploadedTexture::upload(
                    slot,
                    &self.device,
                    ctx,
                    64,
                    64,
                    DXGI_FORMAT_R32G32B32A32_FLOAT,
                    bytes,
                    64 * 16,
                )?;
            }
        }
        let anisotropy = frame.quality.anisotropy.clamp(1, 16);
        if self.anisotropy != anisotropy {
            let mut sampler = None;
            unsafe {
                self.device.CreateSamplerState(
                    &D3D11_SAMPLER_DESC {
                        Filter: if anisotropy == 1 {
                            D3D11_FILTER_MIN_MAG_MIP_LINEAR
                        } else {
                            D3D11_FILTER_ANISOTROPIC
                        },
                        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                        MaxAnisotropy: anisotropy,
                        ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                        MaxLOD: f32::MAX,
                        ..Default::default()
                    },
                    Some(&mut sampler),
                )?;
            }
            self.sampler = sampler.context("莱茵纹理质量")?;
            self.anisotropy = anisotropy;
        }
        let color = OffscreenTarget::ensure(
            &mut self.color,
            &self.device,
            w,
            h,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
        )?
        .clone();
        let transmission = TransmissionTarget::ensure(
            &mut self.transmission,
            &self.device,
            (w as f32 * frame.quality.transmission.clamp(0.25, 1.))
                .round()
                .max(1.) as u32,
            (h as f32 * frame.quality.transmission.clamp(0.25, 1.))
                .round()
                .max(1.) as u32,
        )?
        .clone();
        let shadow = OffscreenTarget::ensure(
            &mut self.shadow,
            &self.device,
            ss,
            ss,
            DXGI_FORMAT_R32_FLOAT,
        )?
        .clone();
        DepthTarget::ensure(&mut self.depth, &self.device, w, h)?;
        DepthTarget::ensure(&mut self.shadow_depth, &self.device, ss, ss)?;
        let atlas_lookup = self.update_atlases(ctx, frame)?;
        self.prints.retain(|album, _| {
            frame
                .instances
                .iter()
                .any(|i| i.print_reveal.is_some() && i.album == *album)
        });
        for instance in frame.instances.iter().filter(|i| i.print_reveal.is_some()) {
            let print = self.prints.entry(instance.album.clone()).or_default();
            // A retiring physical disc owns its loaded print even if rapid
            // navigation evicts its high-resolution bitmap from the UI's LRU.
            if !instance.selected && print.key.is_some() {
                continue;
            }

            let key = (
                frame
                    .selected_covers
                    .get(&instance.album)
                    .or_else(|| frame.covers.get(&instance.album))
                    .map_or(0, |c| c.revision),
                frame.default_cover.as_ref().map_or(0, |c| c.revision),
            );
            if print.key.as_ref() != Some(&key) {
                if print.key.is_none_or(|(revision, _)| revision != key.0) {
                    print.ready_since = frame.elapsed;
                }

                let bitmap = paint_cover(
                    frame
                        .selected_covers
                        .get(&instance.album)
                        .or_else(|| frame.covers.get(&instance.album))
                        .map(|b| b.pixels.as_ref()),
                    1024,
                );
                UploadedTexture::upload(
                    &mut print.actual,
                    &self.device,
                    ctx,
                    1024,
                    1024,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    bitmap.as_raw(),
                    4096,
                )?;
                let base = paint_cover(
                    frame
                        .default_cover
                        .as_ref()
                        .or_else(|| frame.covers.get(&instance.album))
                        .map(|b| b.pixels.as_ref()),
                    1024,
                );
                UploadedTexture::upload(
                    &mut print.jacket,
                    &self.device,
                    ctx,
                    1024,
                    1024,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    base.as_raw(),
                    4096,
                )?;
                print.key = Some(key);
            }
        }
        let mut params = parameters(frame, w, h, ss);
        let all = frame
            .instances
            .iter()
            .map(|i| InstanceData::from_instance(i, [0., 0., 1., 1.]))
            .collect::<Vec<_>>();
        self.upload_instances(ctx, &all)?;
        self.bind_mesh_pipeline(
            ctx,
            &shadow.rtv,
            &self.shadow_depth.as_ref().unwrap().dsv,
            ss,
            ss,
            true,
        );
        // SAFETY: Targets belong to this device and are not currently bound as SRVs.
        unsafe {
            ctx.ClearRenderTargetView(&shadow.rtv, &[1., 1., 1., 1.]);
            ctx.ClearDepthStencilView(
                &self.shadow_depth.as_ref().unwrap().dsv,
                D3D11_CLEAR_DEPTH.0 as u32,
                1.,
                0,
            );
        }
        dx11::update_constant_buffer(ctx, &self.cb, &params)?;
        for mesh in &self.meshes {
            if frame.quality.shadow_size == 0 {
                break;
            }
            if self.asset.materials[mesh.material]
                .name
                .contains("Diffuser")
            {
                self.draw_mesh(ctx, mesh, all.len());
            }
        }

        self.bind_mesh_pipeline(
            ctx,
            &color.rtv,
            &self.depth.as_ref().unwrap().dsv,
            w,
            h,
            false,
        );
        unsafe {
            ctx.ClearRenderTargetView(&color.rtv, &params.background);
            ctx.ClearDepthStencilView(
                &self.depth.as_ref().unwrap().dsv,
                D3D11_CLEAR_DEPTH.0 as u32,
                1.,
                0,
            );
            ctx.PSSetShaderResources(2, Some(&[Some(shadow.srv.clone())]));
            ctx.PSSetShaderResources(
                5,
                Some(&[
                    self.environment.as_ref().map(|t| t.srv.clone()),
                    self.dfg.as_ref().map(|t| t.srv.clone()),
                    self.ltc[0].as_ref().map(|t| t.srv.clone()),
                    self.ltc[1].as_ref().map(|t| t.srv.clone()),
                ]),
            );
        }
        self.draw_opaque(ctx, frame, &mut params, &atlas_lookup)?;

        // The transmission target has its own rasterization and depth at the
        // requested resolution. Scaling the main scene loses subpixel coverage.
        self.bind_mesh_pipeline(
            ctx,
            &transmission.rtv,
            &transmission.dsv,
            transmission.width,
            transmission.height,
            false,
        );
        unsafe {
            ctx.RSSetState(&self.transmission_raster);
            ctx.ClearRenderTargetView(&transmission.rtv, &params.background);
            ctx.ClearDepthStencilView(&transmission.dsv, D3D11_CLEAR_DEPTH.0 as u32, 1., 0);
            ctx.PSSetShaderResources(2, Some(&[Some(shadow.srv.clone())]));
        }
        let mut transmission_params = params;
        transmission_params.viewport = [
            transmission.width as f32,
            transmission.height as f32,
            transmission.width as f32,
            transmission.height as f32,
        ];
        transmission_params.region = [
            0.,
            0.,
            transmission.width as f32,
            transmission.height as f32,
        ];
        self.draw_opaque(ctx, frame, &mut transmission_params, &atlas_lookup)?;
        transmission.resolve(ctx);
        self.bind_mesh_pipeline(
            ctx,
            &color.rtv,
            &self.depth.as_ref().unwrap().dsv,
            w,
            h,
            false,
        );
        unsafe {
            ctx.PSSetShaderResources(
                1,
                Some(&[Some(transmission.srv.clone()), Some(shadow.srv.clone())]),
            );
            ctx.PSSetShaderResources(
                5,
                Some(&[
                    self.environment.as_ref().map(|t| t.srv.clone()),
                    self.dfg.as_ref().map(|t| t.srv.clone()),
                    self.ltc[0].as_ref().map(|t| t.srv.clone()),
                    self.ltc[1].as_ref().map(|t| t.srv.clone()),
                ]),
            );
        }
        self.upload_instances(ctx, &all)?;
        for mesh in &self.meshes {
            let material = &self.asset.materials[mesh.material];
            let day = frame.tone == ArchiveTone::Day;
            let (roughness, transmission, thickness, tint, coat) =
                if material.name.contains("Ivory") {
                    if day {
                        (0.52, 0.64, 0.10, 0xe7e1d8, 0.16)
                    } else {
                        (0.25, 0.88, 0.06, 0xf6fbff, 0.16)
                    }
                } else if material.name.contains("Diffuser") {
                    if day {
                        (0.46, 0.70, 0.05, 0xece6dc, 0.08)
                    } else {
                        (0.38, 0.80, 0.038, 0xc6d6e5, 0.08)
                    }
                } else if day {
                    (0.40 - 0.06 * frame.detail, 0.94, 0.022, 0xfffdf8, 0.08)
                } else {
                    // ob.setTheme runs after the initial shell palette and nb
                    // leaves these effective night colors in place.
                    (0.34 - 0.07 * frame.detail, 0.96, 0.018, 0xf6fbff, 0.08)
                };
            params.optical[0] = if material.name.contains("Ivory") {
                -1.
            } else if material.name.contains("Diffuser") {
                -2.
            } else {
                0.
            };
            params.optical[1] = coat;
            params.material = rgba(tint);
            params.physical = [roughness, transmission, thickness, 1.46];
            dx11::update_constant_buffer(ctx, &self.cb, &params)?;
            self.draw_mesh(ctx, mesh, all.len());
        }
        if frame.tone == ArchiveTone::Night {
            // Transparent points are drawn after the transmissive cases and
            // before screen-space processing. They test depth without writing it.
            params.optical[0] = 3.;
            dx11::update_constant_buffer(ctx, &self.cb, &params)?;
            unsafe {
                ctx.OMSetDepthStencilState(&self.read_only_depth, 0);
                ctx.OMSetBlendState(&self.common.blend_alpha, None, u32::MAX);
            }
            self.draw_mesh(ctx, &self.stars, 1);
        }
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        let ao_ratio = frame.quality.ao_resolution.clamp(0.5, 1.);
        let aw = (w as f32 * ao_ratio).round().max(1.) as u32;
        let ah = (h as f32 * ao_ratio).round().max(1.) as u32;
        let ao = OffscreenTarget::ensure(
            &mut self.ao,
            &self.device,
            aw,
            ah,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )?
        .clone();
        let mut ao_params = params;
        ao_params.viewport[2] = aw as f32;
        ao_params.viewport[3] = ah as f32;
        ao_params.region = [0., 0., aw as f32, ah as f32];
        self.quad(
            ctx,
            &self.ao_ps,
            &ao_params,
            &[
                None,
                None,
                None,
                Some(self.depth.as_ref().unwrap().srv.clone()),
            ],
            &ao.rtv,
            aw,
            ah,
            None,
        )?;
        if frame.quality.antialias == "smaa" {
            let post = OffscreenTarget::ensure(
                &mut self.post,
                &self.device,
                w,
                h,
                DXGI_FORMAT_R8G8B8A8_UNORM,
            )?
            .clone();
            let edges = OffscreenTarget::ensure(
                &mut self.edges,
                &self.device,
                w,
                h,
                DXGI_FORMAT_R8G8B8A8_UNORM,
            )?
            .clone();
            let weights = OffscreenTarget::ensure(
                &mut self.weights,
                &self.device,
                w,
                h,
                DXGI_FORMAT_R8G8B8A8_UNORM,
            )?
            .clone();
            params.region = [0., 0., w as f32, h as f32];
            self.quad(
                ctx,
                &self.present_ps,
                &params,
                &[
                    Some(color.srv),
                    None,
                    Some(ao.srv),
                    Some(self.depth.as_ref().unwrap().srv.clone()),
                ],
                &post.rtv,
                w,
                h,
                None,
            )?;
            if self.smaa_area.is_none() {
                for (slot, bytes) in [
                    (
                        &mut self.smaa_area,
                        include_bytes!("../../shaders/rhine_smaa/area.png").as_slice(),
                    ),
                    (
                        &mut self.smaa_search,
                        include_bytes!("../../shaders/rhine_smaa/search.png").as_slice(),
                    ),
                ] {
                    let bitmap = image::load_from_memory(bytes)?.to_rgba8();
                    UploadedTexture::upload(
                        slot,
                        &self.device,
                        ctx,
                        bitmap.width(),
                        bitmap.height(),
                        DXGI_FORMAT_R8G8B8A8_UNORM,
                        bitmap.as_raw(),
                        bitmap.width() * 4,
                    )?;
                }
            }
            unsafe {
                ctx.ClearRenderTargetView(&edges.rtv, &[0.; 4]);
                ctx.ClearRenderTargetView(&weights.rtv, &[0.; 4]);
                ctx.PSSetSamplers(1, Some(&[Some(self.point_sampler.clone())]));
            }
            self.quad(
                ctx,
                &self.smaa_edges_ps,
                &params,
                &[Some(post.srv.clone())],
                &edges.rtv,
                w,
                h,
                None,
            )?;
            self.quad(
                ctx,
                &self.smaa_weights_ps,
                &params,
                &[
                    Some(edges.srv),
                    self.smaa_area.as_ref().map(|t| t.srv.clone()),
                    self.smaa_search.as_ref().map(|t| t.srv.clone()),
                ],
                &weights.rtv,
                w,
                h,
                None,
            )?;
            params.region = region;
            params.viewport[2] = target_w as f32;
            params.viewport[3] = target_h as f32;
            self.quad(
                ctx,
                &self.smaa_blend_ps,
                &params,
                &[Some(post.srv), Some(weights.srv)],
                target,
                target_w,
                target_h,
                clip,
            )?;
        } else {
            params.region = region;
            params.viewport[2] = target_w as f32;
            params.viewport[3] = target_h as f32;
            self.quad(
                ctx,
                &self.present_ps,
                &params,
                &[
                    Some(color.srv),
                    None,
                    Some(ao.srv),
                    Some(self.depth.as_ref().unwrap().srv.clone()),
                ],
                target,
                target_w,
                target_h,
                clip,
            )?;
        }
        Ok(())
    }
    fn draw_opaque(
        &self,
        ctx: &ID3D11DeviceContext,
        frame: &ArchiveFrame,
        params: &mut Params,
        atlas_lookup: &HashMap<String, (usize, usize)>,
    ) -> Result<()> {
        params.optical[0] = 2.;
        params.material = params.floor;
        dx11::update_constant_buffer(ctx, &self.cb, params)?;
        self.upload_instances(
            ctx,
            &[InstanceData {
                pose: [0.; 4],
                atlas: [0., 0., 1., 1.],
                orientation: [0., 1., 0., 0.],
            }],
        )?;
        self.draw_mesh(ctx, &self.floor, 1);
        params.optical[0] = 1.;
        params.optical[1] = 0.;
        params.material = [1.; 4];
        dx11::update_constant_buffer(ctx, &self.cb, params)?;
        for (page_index, page) in self.atlas.iter().enumerate() {
            let instances = frame
                .instances
                .iter()
                .filter(|i| i.print_reveal.is_none())
                .filter_map(|i| {
                    let &(page, slot) = atlas_lookup.get(&i.album)?;
                    (page == page_index).then(|| {
                        InstanceData::from_instance(
                            i,
                            [
                                (slot % 16) as f32 / 16.,
                                (slot / 16) as f32 / 16.,
                                1. / 16.,
                                1. / 16.,
                            ],
                        )
                    })
                })
                .collect::<Vec<_>>();
            if instances.is_empty() {
                continue;
            }
            self.upload_instances(ctx, &instances)?;
            unsafe {
                ctx.PSSetShaderResources(0, Some(&[page.texture.as_ref().map(|t| t.srv.clone())]));
            }
            self.draw_mesh(ctx, &self.paper, instances.len());
        }
        for (instance, reveal) in frame
            .instances
            .iter()
            .filter_map(|i| i.print_reveal.map(|r| (i, r)))
        {
            // With demo jackets selected, reveal the actual print as it lifts.
            // Otherwise the selected print is always the real artwork. An external
            // occurrence can have a full-resolution cover without any atlas tile.
            params.optical[1] = if frame.default_cover.is_some() {
                // Fixed 0.2.9 CoverReveal: the printed artwork completes while
                // the case is clearing the shelf, not at the very end of lift.
                let ease = |p: f32| {
                    let t = p.clamp(0., 1.);
                    t * t * (3. - 2. * t)
                };
                let ready = frame.elapsed - self.prints[&instance.album].ready_since;
                ease((reveal - 0.04) / 0.58) * ease(ready / 0.24)
            } else {
                1.
            };
            dx11::update_constant_buffer(ctx, &self.cb, params)?;
            self.upload_instances(
                ctx,
                &[InstanceData::from_instance(instance, [0., 0., 1., 1.])],
            )?;
            let print = &self.prints[&instance.album];
            unsafe {
                ctx.PSSetShaderResources(0, Some(&[print.jacket.as_ref().map(|t| t.srv.clone())]));
                ctx.PSSetShaderResources(4, Some(&[print.actual.as_ref().map(|t| t.srv.clone())]));
            }
            self.draw_mesh(ctx, &self.paper, 1);
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn quad(
        &self,
        ctx: &ID3D11DeviceContext,
        shader: &ID3D11PixelShader,
        params: &Params,
        textures: &[Option<ID3D11ShaderResourceView>],
        target: &ID3D11RenderTargetView,
        w: u32,
        h: u32,
        clip: Option<windows::Win32::Foundation::RECT>,
    ) -> Result<()> {
        dx11::update_constant_buffer(ctx, &self.cb, params)?;
        dx11::draw_quad_pass(
            ctx,
            &self.quad_vs,
            shader,
            &self.cb,
            textures,
            &self.common.linear_clamp_sampler,
            target,
            w,
            h,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            if clip.is_some() {
                &self.common.rasterizer_scissor
            } else {
                &self.common.rasterizer_none
            },
            clip,
        );
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
    fn update_atlases(
        &mut self,
        ctx: &ID3D11DeviceContext,
        frame: &ArchiveFrame,
    ) -> Result<HashMap<String, (usize, usize)>> {
        let mut keys = frame
            .instances
            .iter()
            .filter(|i| !i.selected)
            .map(|i| {
                (
                    i.album.clone(),
                    frame
                        .default_cover
                        .as_ref()
                        .or_else(|| frame.covers.get(&i.album))
                        .map_or(0, |c| c.revision),
                )
            })
            .collect::<Vec<_>>();
        keys.sort();
        keys.dedup();
        let mut lookup = HashMap::new();
        for (page_index, chunk) in keys.chunks(256).enumerate() {
            if self.atlas.len() <= page_index {
                self.atlas.push(AtlasPage {
                    keys: Vec::new(),
                    texture: None,
                });
            }
            let page = &mut self.atlas[page_index];
            if page.keys != chunk {
                let mut bitmap = image::RgbaImage::new(4096, 4096);
                for (slot, (id, _)) in chunk.iter().enumerate() {
                    let tile = paint_cover(
                        frame
                            .default_cover
                            .as_ref()
                            .or_else(|| frame.covers.get(id))
                            .map(|b| b.pixels.as_ref()),
                        256,
                    );
                    image::imageops::replace(
                        &mut bitmap,
                        &tile,
                        ((slot % 16) * 256) as i64,
                        ((slot / 16) * 256) as i64,
                    );
                }
                UploadedTexture::upload(
                    &mut page.texture,
                    &self.device,
                    ctx,
                    4096,
                    4096,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    bitmap.as_raw(),
                    16384,
                )?;
                page.keys = chunk.to_vec();
            }
            for (slot, (id, _)) in chunk.iter().enumerate() {
                lookup.insert(id.clone(), (page_index, slot));
            }
        }
        self.atlas.truncate(keys.len().div_ceil(256));
        Ok(lookup)
    }
    fn upload_instances(&self, ctx: &ID3D11DeviceContext, values: &[InstanceData]) -> Result<()> {
        anyhow::ensure!(values.len() <= 1024, "莱茵可见实例超过GPU批次容量");
        if values.is_empty() {
            return Ok(());
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(
                &self.instances,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            std::ptr::copy_nonoverlapping(values.as_ptr(), mapped.pData.cast(), values.len());
            ctx.Unmap(&self.instances, 0);
        }
        Ok(())
    }
    fn bind_mesh_pipeline(
        &self,
        ctx: &ID3D11DeviceContext,
        target: &ID3D11RenderTargetView,
        depth: &ID3D11DepthStencilView,
        w: u32,
        h: u32,
        shadow: bool,
    ) {
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), depth);
            ctx.OMSetDepthStencilState(&self.depth_state, 0);
            ctx.OMSetBlendState(&self.common.blend_opaque, None, u32::MAX);
            ctx.RSSetState(&self.raster);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: w as f32,
                Height: h as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(
                if shadow {
                    &self.shadow_vs
                } else {
                    &self.mesh_vs
                },
                None,
            );
            ctx.PSSetShader(
                if shadow {
                    &self.shadow_ps
                } else {
                    &self.mesh_ps
                },
                None,
            );
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        }
    }
    fn draw_mesh(&self, ctx: &ID3D11DeviceContext, mesh: &GpuMesh, count: usize) {
        if count == 0 {
            return;
        }
        unsafe {
            ctx.IASetVertexBuffers(
                0,
                2,
                Some([Some(mesh.vertices.clone()), Some(self.instances.clone())].as_ptr()),
                Some(
                    [
                        std::mem::size_of::<Vertex>() as u32,
                        std::mem::size_of::<InstanceData>() as u32,
                    ]
                    .as_ptr(),
                ),
                Some([0, 0].as_ptr()),
            );
            ctx.IASetIndexBuffer(&mesh.indices, DXGI_FORMAT_R32_UINT, 0);
            ctx.DrawIndexedInstanced(mesh.count, count as u32, 0, 0, 0);
        }
    }
}
fn dynamic_buffer(device: &ID3D11Device, size: usize) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: size as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    unsafe {
        device.CreateBuffer(&desc, None, Some(&mut buffer))?;
    }
    buffer.context("莱茵实例缓冲")
}
fn immutable_buffer(
    device: &ID3D11Device,
    bytes: &[u8],
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes.len() as u32,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        ..Default::default()
    };
    let mut buffer = None;
    unsafe {
        device.CreateBuffer(&desc, Some(&data), Some(&mut buffer))?;
    }
    buffer.context("莱茵几何缓冲")
}
fn upload_mesh(device: &ID3D11Device, mesh: &Mesh) -> Result<GpuMesh> {
    Ok(GpuMesh {
        vertices: immutable_buffer(
            device,
            bytemuck::cast_slice(&mesh.vertices),
            D3D11_BIND_VERTEX_BUFFER,
        )?,
        indices: immutable_buffer(
            device,
            bytemuck::cast_slice(&mesh.indices),
            D3D11_BIND_INDEX_BUFFER,
        )?,
        count: mesh.indices.len() as u32,
        material: mesh.material,
    })
}
fn paper_mesh() -> Mesh {
    Mesh {
        vertices: vec![
            Vertex {
                position: [-1.35, 0.36, 0.027],
                normal: [0., 0., 1.],
                uv: [0., 1.],
            },
            Vertex {
                position: [1.63, 0.36, 0.027],
                normal: [0., 0., 1.],
                uv: [1., 1.],
            },
            Vertex {
                position: [1.63, 3.34, 0.027],
                normal: [0., 0., 1.],
                uv: [1., 0.],
            },
            Vertex {
                position: [-1.35, 3.34, 0.027],
                normal: [0., 0., 1.],
                uv: [0., 0.],
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        material: 0,
    }
}
/// Camera-aligned stars from Rhine 0.2.9 scene.ts. The fixed 32-bit seed
/// and the original orthographic texture coordinates keep stars in the same
/// places when the viewport changes. Four corners replace WebGL point size.
fn star_mesh() -> Mesh {
    let mut seed = 417u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(seed) / 4_294_967_296. * 2. - 1.) as f32
    };
    let mut vertices = Vec::with_capacity(140 * 4);
    let mut indices = Vec::with_capacity(140 * 6);
    for i in 0..140 {
        let center = [random(), random(), 0.];
        for corner in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            vertices.push(Vertex {
                position: center,
                normal: [0., 0., 1.],
                uv: corner,
            });
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|n| i * 4 + n));
    }
    Mesh {
        vertices,
        indices,
        material: 0,
    }
}

fn floor_mesh() -> Mesh {
    Mesh {
        vertices: vec![
            Vertex {
                position: [-100., -4.63, -100.],
                normal: [0., 1., 0.],
                uv: [0., 0.],
            },
            Vertex {
                position: [-100., -4.63, 100.],
                normal: [0., 1., 0.],
                uv: [0., 1.],
            },
            Vertex {
                position: [100., -4.63, 100.],
                normal: [0., 1., 0.],
                uv: [1., 1.],
            },
            Vertex {
                position: [100., -4.63, -100.],
                normal: [0., 1., 0.],
                uv: [1., 0.],
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        material: 0,
    }
}
fn paint_cover(image: Option<&image::RgbaImage>, size: u32) -> image::RgbaImage {
    let mut canvas = image::RgbaImage::new(size, size);
    if let Some(image) = image {
        let margin = size / 64;
        let inside = size - margin * 2;
        let scale = (inside as f32 / image.width().max(1) as f32)
            .min(inside as f32 / image.height().max(1) as f32);
        let w = (image.width() as f32 * scale).round().max(1.) as u32;
        let h = (image.height() as f32 * scale).round().max(1.) as u32;
        let resized = image::imageops::resize(image, w, h, image::imageops::FilterType::Lanczos3);
        image::imageops::replace(
            &mut canvas,
            &resized,
            ((size - w) / 2) as i64,
            ((size - h) / 2) as i64,
        );
    }
    canvas
}
fn rgba(rgb: u32) -> [f32; 4] {
    [
        ((rgb >> 16) & 255) as f32 / 255.,
        ((rgb >> 8) & 255) as f32 / 255.,
        (rgb & 255) as f32 / 255.,
        1.,
    ]
}
fn linear_rgba(rgb: u32) -> [f32; 4] {
    let mut c = rgba(rgb);
    for v in &mut c[..3] {
        *v = if *v <= 0.04045 {
            *v / 12.92
        } else {
            ((*v + 0.055) / 1.055).powf(2.4)
        }
    }
    c
}
fn parameters(frame: &ArchiveFrame, w: u32, h: u32, ss: u32) -> Params {
    let projection = frame.camera.view_projection(w as f32, h as f32);
    let light_position = Vec3::new(-6., 14., -5.);
    let light = light_position.normalize();
    let light_projection = Mat4::orthographic_rh(-16., 16., -15., 15., 0.1, 45.)
        * Mat4::look_at_rh(light_position, Vec3::ZERO, Vec3::Y);
    let (background, floor) = match frame.tone {
        ArchiveTone::Day => (0xeae5e1, 0xd8c9b9),
        ArchiveTone::Night => (0x07111f, 0x0b1828),
        ArchiveTone::Dusk => (0xb9c7cc, 0xa6b8c0),
    };
    let camera = Vec3::from_array(frame.camera.position);
    let forward = (Vec3::from_array(frame.camera.aim) - camera).normalize();
    let origin = frame
        .instances
        .iter()
        .find(|i| i.selected)
        .map_or(Vec3::new(0., -1.58, -2.17), |i| {
            Vec3::from_array(i.position)
        });
    let focal_distance = (origin + Vec3::new(0., 2., 0.) - camera).dot(forward);
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward).normalize();
    let spot_target = frame.light_anchor;
    let spot_position = spot_target + (right * (-6.) + up * (-2.2) - forward * 4.5) * 8.;
    Params {
        view_projection: projection.to_cols_array_2d(),
        light_projection: light_projection.to_cols_array_2d(),
        inverse_projection: projection.inverse().to_cols_array_2d(),
        camera: [
            frame.camera.position[0],
            frame.camera.position[1],
            frame.camera.position[2],
            if frame.tone == ArchiveTone::Night {
                1.08
            } else {
                1.05
            },
        ],
        background: linear_rgba(background),
        light: [light.x, light.y, light.z, 1.],
        floor: rgba(floor),
        material: [1.; 4],
        physical: [0.34, 0.96, 0.018, 1.46],
        optical: [
            0.,
            0.08,
            if frame.tone == ArchiveTone::Day {
                1.
            } else {
                0.
            },
            frame.detail,
        ],
        viewport: [w as f32, h as f32, w as f32, h as f32],
        region: [0., 0., w as f32, h as f32],
        settings: [
            frame.quality.ao_samples.min(64) as f32,
            frame.quality.depth_of_field / 100.,
            focal_distance,
            if frame.quality.shadow_size == 0 {
                0.
            } else {
                ss as f32
            },
        ],
        spot_position: [
            spot_position.x,
            spot_position.y,
            spot_position.z,
            if frame.tone == ArchiveTone::Night {
                130. * 64.
            } else {
                70. * 64.
            },
        ],
        spot_target: [spot_target.x, spot_target.y, spot_target.z, 0.],
        camera_forward: [forward.x, forward.y, forward.z, 0.],
        row_column: frame.row_column.extend(0.).to_array(),
        row_settings: [
            frame.lighting.mode_index(),
            frame.lighting.strength,
            frame.lighting.width,
            frame.lighting.offset,
        ],
        row_options: [
            frame.lighting.day_gain,
            frame.lighting.fill,
            frame.detail * frame.detail * (3. - 2. * frame.detail),
            0.,
        ],
        selected_origin: frame
            .light_column
            .extend(camera.distance(Vec3::from_array(frame.camera.aim)))
            .to_array(),
    }
}
#[derive(Default, Clone, Debug)]
pub struct ArchiveGpuCache(Arc<Mutex<Option<Dx11ArchiveRenderer>>>);
#[derive(Debug)]
pub struct ArchiveSurface {
    pub asset: Arc<CaseAsset>,
    pub frame: ArchiveFrame,
    pub cache: ArchiveGpuCache,
}
impl CustomGpuSurface for ArchiveSurface {
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let (device, context, target) = unsafe {
            (
                dx11::clone_borrowed_com::<ID3D11Device>(ctx.device).context("莱茵GPUI设备")?,
                dx11::clone_borrowed_com::<ID3D11DeviceContext>(ctx.device_context)
                    .context("莱茵GPUI上下文")?,
                dx11::clone_borrowed_com::<ID3D11RenderTargetView>(ctx.render_target_view)
                    .context("莱茵GPUI目标")?,
            )
        };
        let mut cache = self.cache.0.lock();
        if cache
            .as_ref()
            .is_none_or(|r| !dx11::same_com_device(&r.device, ctx.device))
        {
            *cache = Some(Dx11ArchiveRenderer::new(&device, self.asset.clone())?);
        }
        let b = ctx.bounds;
        let clip = dx11::content_mask_to_scissor(
            &ContentMask {
                bounds: b.intersect(&ctx.content_mask.bounds),
            },
            ctx.viewport_width,
            ctx.viewport_height,
        );
        cache.as_mut().unwrap().render(
            &context,
            &self.frame,
            &target,
            ctx.viewport_width,
            ctx.viewport_height,
            [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0],
            Some(clip),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmission_resolves_float_color_and_mips_after_resize() -> Result<()> {
        let dx = dx11::Dx11Context::new_headless()?;
        let mut target = None;
        for (width, height) in [(14, 10), (7, 5), (11, 9)] {
            let transmission = TransmissionTarget::ensure(&mut target, &dx.device, width, height)?;
            for (texture, samples, format) in [
                (&transmission.texture, 1, DXGI_FORMAT_R16G16B16A16_FLOAT),
                (
                    &transmission.multisampled,
                    4,
                    DXGI_FORMAT_R16G16B16A16_FLOAT,
                ),
                (&transmission._depth, 4, DXGI_FORMAT_D32_FLOAT),
            ] {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                unsafe { texture.GetDesc(&mut desc) };
                assert_eq!((desc.Width, desc.Height), (width, height));
                assert_eq!(desc.SampleDesc.Count, samples);
                assert_eq!(desc.Format, format);
            }
            unsafe {
                dx.context
                    .ClearRenderTargetView(&transmission.rtv, &[0.25, 0.5, 0.75, 1.]);
            }
            transmission.resolve(&dx.context);
            // Read both the resolved image and a generated lower mip. A target
            // size/sample mismatch leaves these pixels unwritten on D3D11.
            for mip in 0..=1 {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: width >> mip,
                    Height: height >> mip,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                let mut staging = None;
                unsafe { dx.device.CreateTexture2D(&desc, None, Some(&mut staging))? };
                let staging = staging.context("transmission test readback")?;
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                unsafe {
                    dx.context.CopySubresourceRegion(
                        &staging,
                        0,
                        0,
                        0,
                        0,
                        &transmission.texture,
                        mip,
                        None,
                    );
                    dx.context
                        .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                    let pixel = std::ptr::read_unaligned(mapped.pData.cast::<[u16; 4]>());
                    dx.context.Unmap(&staging, 0);
                    assert_eq!(pixel, [0x3400, 0x3800, 0x3a00, 0x3c00]);
                }
            }
        }
        Ok(())
    }
}
