//! Shared Direct3D 11 device, offscreen render-target, staging readback, and LRU helpers.

use anyhow::{Context, Result};
use bytemuck::Pod;
use std::collections::VecDeque;
use std::ffi::c_void;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_ZERO, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL,
    D3D11_COMPARISON_ALWAYS, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE,
    D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState,
    ID3D11Buffer, ID3D11DepthStencilState, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows_core::Interface;

#[allow(dead_code)]
pub(crate) mod compiled_shaders {
    include!(concat!(env!("OUT_DIR"), "/fx_shaders_bytes.rs"));
}

/// Bounded in-memory LRU cache used for displacement maps, specular maps, and mastered covers.
#[derive(Debug, Clone)]
pub(crate) struct SmallLruCache<K, V> {
    capacity: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V: Clone> SmallLruCache<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub(crate) fn get(&mut self, key: &K) -> Option<V> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let item = self.entries.remove(pos)?;
        let val = item.1.clone();
        self.entries.push_back(item);
        Some(val)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, value));
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Standalone Direct3D 11 device/context pair for offscreen rendering and tests.
#[derive(Clone, Debug)]
pub struct Dx11Context {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub is_warp: bool,
}

impl Dx11Context {
    /// Creates a headless Direct3D 11 device, preferring hardware acceleration
    /// and falling back to WARP software rasterization on headless machines.
    pub fn new_headless() -> Result<Self> {
        let levels = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
        ];
        // D3D11CreateDevice requires a null adapter when passing a driver type.
        if let Ok((device, context)) = try_create_device(D3D_DRIVER_TYPE_HARDWARE, &levels) {
            return Ok(Self {
                device,
                context,
                is_warp: false,
            });
        }
        let (device, context) = try_create_device(D3D_DRIVER_TYPE_WARP, &levels)
            .context("creating headless DX11 device (both hardware and WARP failed)")?;
        Ok(Self {
            device,
            context,
            is_warp: true,
        })
    }

    /// Reads an offscreen `ID3D11Texture2D` back into CPU RGBA8 bytes.
    pub fn readback_rgba(&self, texture: &ID3D11Texture2D) -> Result<image::RgbaImage> {
        readback_texture_rgba(&self.device, &self.context, texture)
    }
}

fn try_create_device(
    driver_type: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE,
    levels: &[D3D_FEATURE_LEVEL],
) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let flags = windows::Win32::Graphics::Direct3D11::D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut achieved = D3D_FEATURE_LEVEL::default();
    // SAFETY: Output pointers are valid stack locations and `levels` is a valid slice.
    unsafe {
        D3D11CreateDevice(
            None,
            driver_type,
            windows::Win32::Foundation::HMODULE::default(),
            flags,
            Some(levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut achieved),
            Some(&mut context),
        )?;
    }
    Ok((
        device.context("missing ID3D11Device")?,
        context.context("missing ID3D11DeviceContext")?,
    ))
}

/// Safely clones a borrowed COM interface from a raw pointer without taking ownership.
///
/// # Safety
/// `raw` must either be null or point to a live COM object of interface `I` for
/// the duration of this call.
pub(crate) unsafe fn clone_borrowed_com<I: Interface>(raw: *mut c_void) -> Option<I> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees `raw` points to a valid live COM interface `I`.
    unsafe { I::from_raw_borrowed(&raw) }.cloned()
}

/// Checks if a cached DX11 device still matches an incoming raw `ID3D11Device*`.
pub(crate) fn same_com_device(cached: &ID3D11Device, raw_device: *mut c_void) -> bool {
    !raw_device.is_null() && cached.as_raw() == raw_device
}

/// Reusable offscreen render target bound as both RTV and SRV.
#[derive(Clone, Debug)]
pub struct OffscreenTarget {
    pub width: u32,
    pub height: u32,
    pub format: DXGI_FORMAT,
    pub texture: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub srv: ID3D11ShaderResourceView,
}

impl OffscreenTarget {
    pub fn ensure<'a>(
        slot: &'a mut Option<Self>,
        device: &ID3D11Device,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<&'a Self> {
        let w = width.max(1);
        let h = height.max(1);
        let matches = slot
            .as_ref()
            .is_some_and(|t| t.width == w && t.height == h && t.format == format);
        if !matches {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture: Option<ID3D11Texture2D> = None;
            // SAFETY: Valid texture descriptor and initialized `ID3D11Device`.
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
            let texture = texture.context("missing ID3D11Texture2D")?;

            let mut rtv: Option<ID3D11RenderTargetView> = None;
            // SAFETY: Creating RTV for the newly allocated render target texture.
            unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut rtv))? };
            let rtv = rtv.context("missing ID3D11RenderTargetView")?;

            let mut srv: Option<ID3D11ShaderResourceView> = None;
            // SAFETY: Creating SRV for the newly allocated texture.
            unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv))? };
            let srv = srv.context("missing ID3D11ShaderResourceView")?;

            *slot = Some(Self {
                width: w,
                height: h,
                format,
                texture,
                rtv,
                srv,
            });
        }
        Ok(slot.as_ref().expect("offscreen target allocated"))
    }
}

/// Reusable shader-resource-only texture for CPU uploads (e.g. cover sprites, video planes).
#[derive(Clone, Debug)]
pub(crate) struct UploadedTexture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: DXGI_FORMAT,
    pub(crate) texture: ID3D11Texture2D,
    pub(crate) srv: ID3D11ShaderResourceView,
}

impl UploadedTexture {
    pub(crate) fn upload(
        slot: &mut Option<Self>,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Result<ID3D11ShaderResourceView> {
        let w = width.max(1);
        let h = height.max(1);
        let matches = slot
            .as_ref()
            .is_some_and(|t| t.width == w && t.height == h && t.format == format);
        if !matches {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: row_pitch,
                SysMemSlicePitch: 0,
            };
            let mut texture: Option<ID3D11Texture2D> = None;
            // SAFETY: `bytes` covers at least `row_pitch * h` readable bytes or caller validated dimensions.
            unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut texture))? };
            let texture = texture.context("creating uploaded texture")?;
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            // SAFETY: Valid texture handle.
            unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv))? };
            let srv = srv.context("creating SRV for uploaded texture")?;
            *slot = Some(Self {
                width: w,
                height: h,
                format,
                texture,
                srv: srv.clone(),
            });
            return Ok(srv);
        }

        let target = slot.as_ref().expect("uploaded texture exists");
        // SAFETY: Updating subresource 0 with matching row_pitch and valid pointer.
        unsafe {
            context.UpdateSubresource(
                &target.texture,
                0,
                None,
                bytes.as_ptr().cast(),
                row_pitch,
                0,
            );
        }
        Ok(target.srv.clone())
    }
}

/// Shared common DX11 pipeline state objects bound across multi-pass effects.
#[derive(Clone, Debug)]
pub(crate) struct CommonPipelineObjects {
    pub(crate) linear_clamp_sampler: ID3D11SamplerState,
    pub(crate) blend_opaque: ID3D11BlendState,
    pub(crate) blend_alpha: ID3D11BlendState,
    pub(crate) depth_disabled: ID3D11DepthStencilState,
    pub(crate) rasterizer_none: ID3D11RasterizerState,
    pub(crate) rasterizer_scissor: ID3D11RasterizerState,
}

impl CommonPipelineObjects {
    pub(crate) fn new(device: &ID3D11Device) -> Result<Self> {
        let linear_clamp_sampler = create_linear_clamp_sampler(device)?;
        let blend_opaque = create_blend_state(device, false)?;
        let blend_alpha = create_blend_state(device, true)?;
        let depth_disabled = create_depth_disabled_state(device)?;
        let rasterizer_none = create_rasterizer_state(device, false)?;
        let rasterizer_scissor = create_rasterizer_state(device, true)?;
        Ok(Self {
            linear_clamp_sampler,
            blend_opaque,
            blend_alpha,
            depth_disabled,
            rasterizer_none,
            rasterizer_scissor,
        })
    }
}

pub(crate) fn create_vertex_shader(
    device: &ID3D11Device,
    dxbc: &[u8],
) -> Result<ID3D11VertexShader> {
    let mut shader: Option<ID3D11VertexShader> = None;
    // SAFETY: `dxbc` is precompiled by `fxc.exe` at build time.
    unsafe { device.CreateVertexShader(dxbc, None, Some(&mut shader))? };
    shader.context("missing ID3D11VertexShader")
}

pub(crate) fn create_pixel_shader(device: &ID3D11Device, dxbc: &[u8]) -> Result<ID3D11PixelShader> {
    let mut shader: Option<ID3D11PixelShader> = None;
    // SAFETY: `dxbc` is precompiled by `fxc.exe` at build time.
    unsafe { device.CreatePixelShader(dxbc, None, Some(&mut shader))? };
    shader.context("missing ID3D11PixelShader")
}

pub(crate) fn create_constant_buffer<T: Pod>(device: &ID3D11Device) -> Result<ID3D11Buffer> {
    const {
        assert!(std::mem::size_of::<T>() > 0);
        assert!(std::mem::size_of::<T>().is_multiple_of(16));
    }
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer: Option<ID3D11Buffer> = None;
    // SAFETY: ByteWidth is a positive multiple of 16.
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer))? };
    buffer.context("missing ID3D11Buffer")
}

pub(crate) fn update_constant_buffer<T: Pod>(
    context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    value: &T,
) -> Result<()> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: `buffer` is a dynamic constant buffer large enough for `T`.
    unsafe {
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        std::ptr::copy_nonoverlapping(value as *const T, mapped.pData.cast::<T>(), 1);
        context.Unmap(buffer, 0);
    }
    Ok(())
}

pub(crate) fn create_linear_clamp_sampler(device: &ID3D11Device) -> Result<ID3D11SamplerState> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_ALWAYS,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut sampler: Option<ID3D11SamplerState> = None;
    // SAFETY: Valid sampler descriptor.
    unsafe { device.CreateSamplerState(&desc, Some(&mut sampler))? };
    sampler.context("missing ID3D11SamplerState")
}

fn create_blend_state(device: &ID3D11Device, alpha_blend: bool) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = alpha_blend.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    if alpha_blend {
        desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
        desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
        desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
        desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    } else {
        desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
        desc.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
        desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
        desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    }
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    let mut state: Option<ID3D11BlendState> = None;
    // SAFETY: Valid blend descriptor.
    unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
    state.context("missing ID3D11BlendState")
}

fn create_depth_disabled_state(device: &ID3D11Device) -> Result<ID3D11DepthStencilState> {
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: false.into(),
        DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
        DepthFunc: D3D11_COMPARISON_ALWAYS,
        StencilEnable: false.into(),
        ..Default::default()
    };
    let mut state: Option<ID3D11DepthStencilState> = None;
    // SAFETY: Valid depth stencil descriptor.
    unsafe { device.CreateDepthStencilState(&desc, Some(&mut state))? };
    state.context("missing ID3D11DepthStencilState")
}

fn create_rasterizer_state(
    device: &ID3D11Device,
    scissor_enable: bool,
) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: false.into(),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: true.into(),
        ScissorEnable: scissor_enable.into(),
        MultisampleEnable: false.into(),
        AntialiasedLineEnable: false.into(),
    };
    let mut state: Option<ID3D11RasterizerState> = None;
    // SAFETY: Valid rasterizer descriptor.
    unsafe { device.CreateRasterizerState(&desc, Some(&mut state))? };
    state.context("missing ID3D11RasterizerState")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_quad_pass(
    context: &ID3D11DeviceContext,
    vs: &ID3D11VertexShader,
    ps: &ID3D11PixelShader,
    cbuffer: &ID3D11Buffer,
    srvs: &[Option<ID3D11ShaderResourceView>],
    sampler: &ID3D11SamplerState,
    rtv: &ID3D11RenderTargetView,
    viewport_width: u32,
    viewport_height: u32,
    blend: &ID3D11BlendState,
    depth: &ID3D11DepthStencilState,
    rasterizer: &ID3D11RasterizerState,
    scissor: Option<RECT>,
) {
    let vp = [D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: viewport_width.max(1) as f32,
        Height: viewport_height.max(1) as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }];
    let cb = [Some(cbuffer.clone())];
    let samp = [Some(sampler.clone())];
    let rtv_arr = [Some(rtv.clone())];
    // SAFETY: All bound D3D11 objects belong to the active device/context.
    unsafe {
        context.OMSetRenderTargets(Some(&rtv_arr), None);
        context.OMSetBlendState(blend, None, 0xFFFF_FFFF);
        context.OMSetDepthStencilState(depth, 0);
        context.RSSetState(rasterizer);
        context.RSSetViewports(Some(&vp));
        if let Some(rect) = scissor {
            context.RSSetScissorRects(Some(&[rect]));
        }
        context.IASetInputLayout(None);
        context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        context.VSSetShader(vs, None);
        context.PSSetShader(ps, None);
        context.VSSetConstantBuffers(0, Some(&cb));
        context.PSSetConstantBuffers(0, Some(&cb));
        context.PSSetSamplers(0, Some(&samp));
        context.PSSetShaderResources(0, Some(srvs));
        context.Draw(4, 0);
        let clear: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
        context.PSSetShaderResources(0, Some(&clear));
    }
}

/// Clears shader resource slots 0..2 on pixel shader to prevent RTV/SRV hazards.
pub(crate) fn unbind_ps_srvs(context: &ID3D11DeviceContext) {
    let empty: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
    // SAFETY: Valid context; unbinding SRV slots avoids D3D11 state hazards.
    unsafe { context.PSSetShaderResources(0, Some(&empty)) };
}

/// Copies `texture` into a CPU staging buffer and returns an `RgbaImage`.
pub(crate) fn readback_texture_rgba(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
) -> Result<image::RgbaImage> {
    let readback = TextureReadback::new(device, texture)?;
    readback.copy_from(context, texture);
    readback
        .read(context, false)?
        .context("synchronous texture readback did not finish")
}

#[derive(Debug)]
pub(crate) struct TextureReadback {
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
}

impl TextureReadback {
    pub(crate) fn new(device: &ID3D11Device, texture: &ID3D11Texture2D) -> Result<Self> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: Reading texture description from valid GPU texture.
        unsafe { texture.GetDesc(&mut desc) };
        anyhow::ensure!(
            desc.Format == DXGI_FORMAT_R8G8B8A8_UNORM || desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM,
            "unsupported readback format: {:?}",
            desc.Format
        );

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };

        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: Creating CPU-readable staging copy with matching size and format.
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
        Ok(Self {
            staging: staging.context("missing staging readback texture")?,
            width: desc.Width,
            height: desc.Height,
            format: desc.Format,
        })
    }

    pub(crate) fn copy_from(&self, context: &ID3D11DeviceContext, texture: &ID3D11Texture2D) {
        // SAFETY: The source matches the staging resource's device, size, and format.
        unsafe { context.CopyResource(&self.staging, texture) };
    }

    pub(crate) fn try_read(&self, context: &ID3D11DeviceContext) -> Result<Option<image::RgbaImage>> {
        self.read(context, true)
    }

    fn read(
        &self,
        context: &ID3D11DeviceContext,
        nonblocking: bool,
    ) -> Result<Option<image::RgbaImage>> {
        let flags = if nonblocking {
            D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32
        } else {
            0
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: This CPU-readable staging resource is unmapped between reads.
        if let Err(error) = unsafe {
            context.Map(&self.staging, 0, D3D11_MAP_READ, flags, Some(&mut mapped))
        } {
            if nonblocking && error.code() == DXGI_ERROR_WAS_STILL_DRAWING {
                return Ok(None);
            }
            return Err(error.into());
        }

        let width = self.width;
        let height = self.height;
        let row_bytes = (width as usize) * 4;
        let mut pixels = vec![0u8; row_bytes * height as usize];
        // SAFETY: The mapping has `height` rows each strided by `RowPitch >= row_bytes`.
        unsafe {
            let src = mapped.pData as *const u8;
            for row in 0..height as usize {
                let s = src.add(row * mapped.RowPitch as usize);
                let d = pixels.as_mut_ptr().add(row * row_bytes);
                std::ptr::copy_nonoverlapping(s, d, row_bytes);
            }
            context.Unmap(&self.staging, 0);
        }

        if self.format == DXGI_FORMAT_B8G8R8A8_UNORM {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }

        image::RgbaImage::from_raw(width, height, pixels)
            .map(Some)
            .context("failed to build RgbaImage from DX11 staging readback")
    }
}

/// Converts GPUI `ContentMask<ScaledPixels>` to a `RECT` clamped to `[0..vp_w, 0..vp_h]`.
pub(crate) fn content_mask_to_scissor(
    mask: &gpui::ContentMask<gpui::ScaledPixels>,
    vp_w: u32,
    vp_h: u32,
) -> RECT {
    let left = mask.bounds.origin.x.0.floor().max(0.0).min(vp_w as f32) as i32;
    let top = mask.bounds.origin.y.0.floor().max(0.0).min(vp_h as f32) as i32;
    let right = (mask.bounds.origin.x.0 + mask.bounds.size.width.0)
        .ceil()
        .max(left as f32)
        .min(vp_w as f32) as i32;
    let bottom = (mask.bounds.origin.y.0 + mask.bounds.size.height.0)
        .ceil()
        .max(top as f32)
        .min(vp_h as f32) as i32;
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// Helper to create an immutable 2D texture from RGBA8 bytes for GPU tests or overlays.
pub fn create_rgba_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    rgba_pixels: &[u8],
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    anyhow::ensure!(
        rgba_pixels.len() >= (width as usize) * (height as usize) * 4,
        "RGBA pixel buffer too small"
    );
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: rgba_pixels.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    // SAFETY: Descriptor and initial pixel buffer match `width x height x 4`.
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut texture))? };
    let texture = texture.context("missing RGBA texture")?;
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    // SAFETY: Valid texture handle.
    unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv))? };
    let srv = srv.context("missing RGBA SRV")?;
    Ok((texture, srv))
}
