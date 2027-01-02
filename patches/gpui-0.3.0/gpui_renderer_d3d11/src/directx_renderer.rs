use std::{
    ops::Range,
    slice,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result};
use gpui::{
    AtlasTextureId, DevicePixels, GpuSpecs, MonochromeSprite, PaintSurface, PaintedPath, PathCurve,
    PathPaint, PathTile, PlatformAtlas, PolychromeSprite, PrimitiveBatch, Quad, Scene, Shadow,
    Size, SubpixelSprite, Underline, WindowBackgroundAppearance, quad_depth, quad_depth_scale,
};
use gpui::{Bounds, Corners, DrawOrder, Dx11SurfaceContext, ScaledPixels, SurfaceColorSpace, WindowsSurfaceSource};
use gpui_util::ResultExt;
#[cfg(any(feature = "test-support", feature = "window-readback"))]
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::{
    Direct3D11::{D3D11_BIND_RENDER_TARGET, ID3D11RasterizerState},
    Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8_UNORM},
};
#[cfg(debug_assertions)]
use windows::Win32::Graphics::Direct3D11::{D3D11_RLDO_DETAIL, ID3D11Debug};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::{D3D_PRIMITIVE_TOPOLOGY, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP},
            Direct3D11::{
                D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_SHADER_RESOURCE,
                D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_INV_SRC1_COLOR,
                D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_SRC1_COLOR,
                D3D11_BLEND_ZERO, D3D11_BUFFER_DESC, D3D11_CLEAR_DEPTH,
                D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COLOR_WRITE_ENABLE_ALPHA,
                D3D11_COMPARISON_ALWAYS, D3D11_COMPARISON_GREATER, D3D11_CPU_ACCESS_WRITE,
                D3D11_CULL_NONE, D3D11_DEFAULT_STENCIL_READ_MASK, D3D11_DEFAULT_STENCIL_WRITE_MASK,
                D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_STENCILOP_DESC, D3D11_DEPTH_WRITE_MASK,
                D3D11_DEPTH_WRITE_MASK_ALL, D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID,
                D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX, D3D11_MAP_WRITE_DISCARD,
                D3D11_RASTERIZER_DESC, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SAMPLER_DESC,
                D3D11_STENCIL_OP_KEEP, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11BlendState,
                ID3D11Buffer, ID3D11DepthStencilState, ID3D11DepthStencilView, ID3D11Device,
                ID3D11DeviceContext, ID3D11DeviceContext1, ID3D11PixelShader,
                ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
                ID3D11Texture2D, ID3D11VertexShader, ID3DUserDefinedAnnotation,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
                IDCompositionVisual,
            },
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC,
                },
                DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SCALING_STRETCH,
                DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
                IDXGISwapChain1,
            },
        },
    },
    core::{HSTRING, Interface},
};

use crate::FontRenderingParams;
use crate::directx_atlas::DirectXAtlas;
use crate::directx_devices::{DirectXDevices, try_to_recover_from_device_lost};
use crate::directx_renderer::shader_resources::{ShaderModule, ShaderStage, shader_bytes};

const RENDER_TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;

#[cfg(feature = "test-support")]
mod timestamps;

/// Renders GPUI scenes into a window using Direct3D 11.
pub struct D3D11Renderer {
    hwnd: HWND,
    atlas: Arc<DirectXAtlas>,
    devices: Option<DirectXRendererDevices>,
    resources: Option<DirectXResources>,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    surface_scratch: SurfaceScratchResources,
    direct_composition: Option<DirectComposition>,
    font_rendering_params: FontRenderingParams,
    invalidate_devices: Arc<AtomicBool>,

    width: u32,
    height: u32,

    /// Whether we want to skip drwaing due to device lost events.
    ///
    /// In that case we want to discard the first frame that we draw as we got reset in the middle of a frame
    /// meaning we lost all the allocated gpu textures and scene resources.
    skip_draws: bool,
    #[cfg(feature = "test-support")]
    timestamps: timestamps::Timer,
}

#[derive(Default)]
struct SurfaceScratchResources {
    backdrop_texture: Option<ID3D11Texture2D>,
    backdrop_srv: Option<ID3D11ShaderResourceView>,
    backdrop_size: (u32, u32),
    backdrop_frame_id: u64,
    upload_y: Option<ScratchTexture>,
    upload_uv: Option<ScratchTexture>,
}

struct ScratchTexture {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    texture: ID3D11Texture2D,
    srv: Option<ID3D11ShaderResourceView>,
}

impl ScratchTexture {
    fn upload(
        slot: &mut Option<Self>,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Result<Option<ID3D11ShaderResourceView>> {
        let needs_recreate = match slot.as_ref() {
            Some(existing) => {
                existing.width != width || existing.height != height || existing.format != format
            }
            None => true,
        };
        if needs_recreate {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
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
            let mut texture: Option<ID3D11Texture2D> = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
            let texture = texture.context("creating surface scratch texture")?;
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv)) }?;
            *slot = Some(Self {
                width,
                height,
                format,
                texture,
                srv,
            });
        }

        let tex = slot.as_ref().expect("scratch texture initialized");
        unsafe {
            context.UpdateSubresource(&tex.texture, 0, None, bytes.as_ptr().cast(), row_pitch, 0);
        }
        Ok(tex.srv.clone())
    }
}

/// Direct3D objects
#[derive(Clone)]
pub(crate) struct DirectXRendererDevices {
    pub(crate) adapter: IDXGIAdapter1,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub(crate) device: ID3D11Device,
    pub(crate) device_context: ID3D11DeviceContext,
    device_context1: Option<ID3D11DeviceContext1>,
    dxgi_device: Option<IDXGIDevice>,
    annotation: Option<ID3DUserDefinedAnnotation>,
}

struct DirectXResources {
    // Direct3D rendering objects
    swap_chain: IDXGISwapChain1,
    render_target: Option<ID3D11Texture2D>,
    render_target_view: Option<ID3D11RenderTargetView>,
    depth_stencil_texture: ID3D11Texture2D,
    depth_stencil_view: Option<ID3D11DepthStencilView>,
    rasterizer_state: ID3D11RasterizerState,

    // Cached viewport
    viewport: D3D11_VIEWPORT,
}

struct DirectXRenderPipelines {
    shadow_pipeline: PipelineState<Shadow>,
    quad_pipeline: PipelineState<Quad>,
    opaque_quad_pipeline: OpaqueQuadPipeline,
    path_tile_pipeline: PipelineState<PathTile>,
    path_curves: StructuredBuffer<PathCurve>,
    path_paints: StructuredBuffer<PathPaint>,
    underline_pipeline: PipelineState<Underline>,
    mono_sprites: PipelineState<MonochromeSprite>,
    subpixel_sprites: PipelineState<SubpixelSprite>,
    poly_sprites: PipelineState<PolychromeSprite>,
    surface_pipeline: PipelineState<SurfaceInstance>,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct SurfaceInstance {
    order: DrawOrder,
    mode: u32,
    opacity: f32,
    pad: u32,
    bounds: Bounds<ScaledPixels>,
    content_mask: Bounds<ScaledPixels>,
    corner_radii: Corners<ScaledPixels>,
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
}

struct DirectXGlobalElements {
    global_params_buffer: Option<ID3D11Buffer>,
    batch_params_buffer: Option<ID3D11Buffer>,
    sampler: Option<ID3D11SamplerState>,
    surface_sampler: Option<ID3D11SamplerState>,
}

struct Annotation<'a>(&'a ID3DUserDefinedAnnotation);

impl<'a> Annotation<'a> {
    fn new(annotation: &'a ID3DUserDefinedAnnotation, label: HSTRING) -> Self {
        unsafe { annotation.BeginEvent(&label) };
        Self(annotation)
    }
}

impl Drop for Annotation<'_> {
    fn drop(&mut self) {
        unsafe { self.0.EndEvent() };
    }
}

struct DirectComposition {
    comp_device: IDCompositionDevice,
    comp_target: IDCompositionTarget,
    comp_visual: IDCompositionVisual,
}

impl DirectXRendererDevices {
    pub(crate) fn new(
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        let DirectXDevices {
            adapter,
            dxgi_factory,
            device,
            device_context,
        } = directx_devices;
        let dxgi_device = if disable_direct_composition {
            None
        } else {
            Some(device.cast().context("Creating DXGI device")?)
        };
        let annotation = device_context.cast().ok();
        let device_context1 = device_context.cast().ok();

        Ok(Self {
            adapter: adapter.clone(),
            dxgi_factory: dxgi_factory.clone(),
            device: device.clone(),
            device_context: device_context.clone(),
            device_context1,
            dxgi_device,
            annotation,
        })
    }
}

impl D3D11Renderer {
    pub(crate) fn new(
        hwnd: HWND,
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
        font_rendering_params: FontRenderingParams,
        invalidate_devices: Arc<AtomicBool>,
    ) -> Result<Self> {
        if disable_direct_composition {
            log::info!("Direct Composition is disabled.");
        }

        let devices = DirectXRendererDevices::new(directx_devices, disable_direct_composition)
            .context("Creating DirectX devices")?;
        let atlas = Arc::new(DirectXAtlas::new(&devices.device, &devices.device_context));

        let resources = DirectXResources::new(&devices, 1, 1, hwnd, disable_direct_composition)
            .context("Creating DirectX resources")?;
        let globals = DirectXGlobalElements::new(&devices.device)
            .context("Creating DirectX global elements")?;
        let pipelines = DirectXRenderPipelines::new(&devices.device)
            .context("Creating DirectX render pipelines")?;

        let direct_composition = if disable_direct_composition {
            None
        } else {
            let composition = DirectComposition::new(devices.dxgi_device.as_ref().unwrap(), hwnd)
                .context("Creating DirectComposition")?;
            composition
                .set_swap_chain(&resources.swap_chain)
                .context("Setting swap chain for DirectComposition")?;
            Some(composition)
        };

        Ok(Self {
            hwnd,
            atlas,
            devices: Some(devices),
            resources: Some(resources),
            globals,
            pipelines,
            surface_scratch: SurfaceScratchResources::default(),
            direct_composition,
            font_rendering_params,
            invalidate_devices,
            width: 1,
            height: 1,
            skip_draws: false,
            #[cfg(feature = "test-support")]
            timestamps: Default::default(),
        })
    }

    /// Returns the atlas used to store sprites for this renderer.
    pub fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }

    fn pre_draw(
        &self,
        clear_color: &[f32; 4],
        depth_scale: f32,
        opaque_prepass: bool,
    ) -> Result<()> {
        let resources = self.resources.as_ref().expect("resources missing");
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        let FontRenderingParams {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr,
        } = self.font_rendering_params;
        update_buffer(
            device_context,
            self.globals.global_params_buffer.as_ref().unwrap(),
            &[GlobalParams {
                gamma_ratios,
                viewport_size: [resources.viewport.Width, resources.viewport.Height],
                grayscale_enhanced_contrast,
                subpixel_enhanced_contrast,
                is_bgr: is_bgr as u32,
                depth_scale,
                opaque_prepass: opaque_prepass as u32,
                _pad: 0,
            }],
        )?;
        unsafe {
            device_context.ClearRenderTargetView(
                resources
                    .render_target_view
                    .as_ref()
                    .context("missing render target view")?,
                clear_color,
            );
            device_context.ClearDepthStencilView(
                resources
                    .depth_stencil_view
                    .as_ref()
                    .context("missing depth stencil view")?,
                D3D11_CLEAR_DEPTH.0,
                0.0,
                0,
            );
            device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
            device_context.RSSetViewports(Some(slice::from_ref(&resources.viewport)));
            device_context
                .VSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params_buffer)));
            device_context
                .PSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
        }
        Ok(())
    }

    fn discard_depth_buffer(&self) -> Option<()> {
        let context1 = self.devices.as_ref()?.device_context1.as_ref()?;
        let depth_stencil_view = self.resources.as_ref()?.depth_stencil_view.as_ref()?;
        unsafe { context1.DiscardView(depth_stencil_view) };
        Some(())
    }

    #[inline]
    fn present(&mut self) -> Result<()> {
        let result = unsafe {
            self.resources
                .as_ref()
                .expect("resources missing")
                .swap_chain
                .Present(0, DXGI_PRESENT(0))
        };
        result.ok().context("Presenting swap chain failed")
    }

    pub(crate) fn handle_device_lost(&mut self, directx_devices: &DirectXDevices) -> Result<()> {
        try_to_recover_from_device_lost(|| {
            self.handle_device_lost_impl(directx_devices)
                .context("D3D11Renderer handling device lost")
        })
    }

    fn handle_device_lost_impl(&mut self, directx_devices: &DirectXDevices) -> Result<()> {
        let disable_direct_composition = self.direct_composition.is_none();
        #[cfg(feature = "test-support")]
        { self.timestamps = Default::default(); }

        unsafe {
            #[cfg(debug_assertions)]
            if let Some(devices) = &self.devices {
                report_live_objects(&devices.device)
                    .context("Failed to report live objects after device lost")
                    .log_err();
            }

            self.resources.take();
            self.surface_scratch = SurfaceScratchResources::default();
            if let Some(devices) = &self.devices {
                devices.device_context.OMSetRenderTargets(None, None);
                devices.device_context.ClearState();
                devices.device_context.Flush();
                #[cfg(debug_assertions)]
                report_live_objects(&devices.device)
                    .context("Failed to report live objects after device lost")
                    .log_err();
            }

            self.direct_composition.take();
            self.devices.take();
        }

        let devices = DirectXRendererDevices::new(directx_devices, disable_direct_composition)
            .context("Recreating DirectX devices")?;
        let resources = DirectXResources::new(
            &devices,
            self.width,
            self.height,
            self.hwnd,
            disable_direct_composition,
        )
        .context("Creating DirectX resources")?;
        let globals = DirectXGlobalElements::new(&devices.device)
            .context("Creating DirectXGlobalElements")?;
        let pipelines = DirectXRenderPipelines::new(&devices.device)
            .context("Creating DirectXRenderPipelines")?;

        let direct_composition = if disable_direct_composition {
            None
        } else {
            let composition =
                DirectComposition::new(devices.dxgi_device.as_ref().unwrap(), self.hwnd)?;
            composition.set_swap_chain(&resources.swap_chain)?;
            Some(composition)
        };

        self.atlas
            .handle_device_lost(&devices.device, &devices.device_context);

        unsafe {
            devices.device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
        }
        self.devices = Some(devices);
        self.resources = Some(resources);
        self.globals = globals;
        self.pipelines = pipelines;
        self.direct_composition = direct_composition;
        self.skip_draws = true;
        Ok(())
    }

    /// Renders and presents a scene unless drawing is paused after device recovery.
    pub fn draw(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        if self.skip_draws {
            // skip drawing this frame, we just recovered from a device lost event
            // and so likely do not have the textures anymore that are required for drawing
            return Ok(());
        }
        #[cfg(feature = "test-support")]
        let timing = self.devices.as_ref().and_then(|d| self.timestamps.begin(d));
        let rendered = self.render(scene, background_appearance);
        #[cfg(feature = "test-support")]
        if let Some(timing) = timing {
            self.timestamps.end(timing);
        }
        rendered?;
        self.present()
    }

    /// Clear the render target for `background_appearance` and encode every
    /// primitive batch of `scene` into it, without presenting. Shared by
    /// [`draw`](Self::draw) (which then presents) and
    /// [`render_to_image`](Self::render_to_image) (which reads the target back
    /// instead), so the two cannot drift.
    fn render(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        let depth_scale = quad_depth_scale(scene.quads.len());
        let has_custom_surface = scene
            .surfaces
            .iter()
            .any(|surface| matches!(surface.source, WindowsSurfaceSource::Custom(_)));
        self.pre_draw(
            &match background_appearance {
                WindowBackgroundAppearance::Opaque => [1.0f32; 4],
                _ => [0.0f32; 4],
            },
            depth_scale,
            !has_custom_surface,
        )?;
        self.upload_scene_buffers(scene)?;

        let annotation = self
            .devices
            .as_ref()
            .and_then(|devices| devices.annotation.clone())
            .filter(|annotation| unsafe { annotation.GetStatus().as_bool() });

        // Custom surfaces may sample the backdrop or bind their own depth state. The opaque
        // prepass would put later dialogs into that backdrop and let the surface paint over
        // them. Preserve painter order for these scenes; ordinary scenes retain the prepass.
        if !scene.quads.is_empty() && !has_custom_surface {
            let _annotation = annotation.as_ref().map(|annotation| {
                Annotation::new(
                    annotation,
                    HSTRING::from(format!("opaque quads ({})", scene.quads.len())),
                )
            });
            self.draw_opaque_quads(scene.quads.len())?;
        }

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            let _annotation = annotation
                .as_ref()
                .map(|annotation| Annotation::new(annotation, HSTRING::from(batch.label())));

            // Quad shaders assign each quad its own depth.
            // In every other batch type, the depth is fixed to the position of the quad cursor.
            let batch_depth = quad_depth(quad_cursor, depth_scale);
            if matches!(&batch, PrimitiveBatch::Quads(_)) {
                self.set_viewport_depth_range(0.0, 1.0)?;
            } else {
                self.set_viewport_depth_range(batch_depth, batch_depth)?;
            }

            match batch {
                PrimitiveBatch::Shadows(range) => self.draw_shadows(range.start, range.len()),
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    self.draw_quads(range.start, range.len())
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_paths(tiles_start..path_tile_cursor)
                }
                PrimitiveBatch::Underlines(range) => self.draw_underlines(range.start, range.len()),
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    self.draw_monochrome_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    self.draw_subpixel_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    self.draw_polychrome_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(
                    &scene.surfaces[range],
                    batch_depth,
                    !scene.paths.is_empty(),
                ),
                // Native views are only composited on macOS.
                PrimitiveBatch::NativeViews(_) => Ok(()),
            }
            .with_context(|| {
                format!(
                    "scene too large:\
                    {} paths, {} shadows, {} quads, {} underlines, {} mono, {} subpixel, {} poly, {} surfaces",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                )
            })?;
        }
        self.discard_depth_buffer();
        Ok(())
    }

    /// Render `scene` to an offscreen CPU image **without presenting** so
    /// the window need never be shown or visible (the macOS headless path
    /// goes through MetalRenderer; this is the Windows analogue). Draws into
    /// the existing render target, copies it into a `D3D11_USAGE_STAGING`
    /// texture, maps it, and converts BGRA to RGBA.
    #[cfg(any(feature = "test-support", feature = "window-readback"))]
    pub fn render_to_image(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<image::RgbaImage> {
        // A pending device-lost recovery (`skip_draws`) leaves the atlas holding
        // tile references from the previous device; drawing before the forced
        // re-render rebuilds them panics in `DirectXAtlasTextures::texture`.
        anyhow::ensure!(
            !self.skip_draws,
            "render_to_image unavailable while recovering from a lost device"
        );
        self.render(scene, background_appearance)?;

        let devices = self.devices.as_ref().context("devices missing")?;
        let device = &devices.device;
        let context = &devices.device_context;
        let resources = self.resources.as_ref().context("resources missing")?;
        let render_target = resources
            .render_target
            .as_ref()
            .context("render target missing")?;

        // A CPU-readable copy of the render target.
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { render_target.GetDesc(&mut desc) };
        let width = desc.Width;
        let height = desc.Height;
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            MipLevels: 1,
            ArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..desc
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
        let staging = staging.context("creating staging texture")?;
        unsafe { context.CopyResource(&staging, render_target) };

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
        let row_bytes = (width as usize) * 4;
        let mut pixels = vec![0u8; row_bytes * height as usize];
        // SAFETY: `Map` succeeded, so `pData` points at `RowPitch * height`
        // readable bytes for as long as the mapping is held, and `RowPitch >=
        // row_bytes` (it only ever adds trailing padding). `pixels` is sized
        // `row_bytes * height`, so every copy stays in bounds on both sides,
        // and the regions cannot overlap (`pixels` is a fresh allocation).
        unsafe {
            let src = mapped.pData as *const u8;
            for row in 0..height as usize {
                let s = src.add(row * mapped.RowPitch as usize);
                let d = pixels.as_mut_ptr().add(row * row_bytes);
                std::ptr::copy_nonoverlapping(s, d, row_bytes);
            }
            context.Unmap(&staging, 0);
        }
        // The render target is BGRA; image::RgbaImage expects RGBA.
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        image::RgbaImage::from_raw(width, height, pixels)
            .context("Failed to build RgbaImage from staging readback")
    }

    fn set_viewport_depth_range(&self, minimum_depth: f32, maximum_depth: f32) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        // Equal endpoints collapse every shader depth to the same value.
        let viewport = D3D11_VIEWPORT {
            MinDepth: minimum_depth,
            MaxDepth: maximum_depth,
            ..resources.viewport
        };
        unsafe {
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)))
        };
        Ok(())
    }

    fn draw_opaque_quads(&self, quad_count: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.opaque_quad_pipeline.draw(
            &devices.device_context,
            &self.pipelines.quad_pipeline,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            quad_count as u32,
        )
    }

    /// Resizes the render target, requesting device recovery if the resize fails.
    pub fn resize(&mut self, new_size: Size<DevicePixels>) {
        if let Err(error) = self.try_resize(new_size) {
            log::error!("Failed to resize renderer, invalidating devices: {error}");
            // The vsync thread must recreate the devices because the window lost its render target.
            self.invalidate_devices.store(true, Ordering::Release);
        }
    }

    fn try_resize(&mut self, new_size: Size<DevicePixels>) -> Result<()> {
        let width = new_size.width.0.max(1) as u32;
        let height = new_size.height.0.max(1) as u32;
        if self.width == width && self.height == height {
            return Ok(());
        }
        self.width = width;
        self.height = height;

        // Clear the render target before resizing
        let devices = self.devices.as_ref().context("devices missing")?;
        unsafe { devices.device_context.OMSetRenderTargets(None, None) };
        let resources = self.resources.as_mut().context("resources missing")?;
        resources.render_target.take();
        resources.render_target_view.take();

        // Resizing the swap chain requires a call to the underlying DXGI adapter, which can return the device removed error.
        // The app might have moved to a monitor that's attached to a different graphics device.
        // When a graphics device is removed or reset, the desktop resolution often changes, resulting in a window size change.
        // But here we just return the error, because we are handling device lost scenarios elsewhere.
        unsafe {
            resources
                .swap_chain
                .ResizeBuffers(
                    BUFFER_COUNT as u32,
                    width,
                    height,
                    RENDER_TARGET_FORMAT,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .context("Failed to resize swap chain")?;
        }

        self.surface_scratch.backdrop_texture = None;
        self.surface_scratch.backdrop_srv = None;
        self.surface_scratch.backdrop_size = (0, 0);
        resources.recreate_resources(devices, width, height)?;

        unsafe {
            devices.device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
        }

        Ok(())
    }

    fn upload_scene_buffers(&mut self, scene: &Scene) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;

        if !scene.shadows.is_empty() {
            self.pipelines.shadow_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.shadows,
            )?;
        }

        if !scene.quads.is_empty() {
            self.pipelines.quad_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.quads,
            )?;
        }

        if !scene.paths.is_empty() {
            let mut paints = Vec::with_capacity(scene.paths.len());
            let mut curves = Vec::new();
            let mut tiles = Vec::new();
            for path in &scene.paths {
                path.append_to(&mut paints, &mut curves, &mut tiles);
            }

            self.pipelines.path_tile_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &tiles,
            )?;
            self.pipelines
                .path_curves
                .write(&devices.device, &devices.device_context, &curves)?;
            self.pipelines
                .path_paints
                .write(&devices.device, &devices.device_context, &paints)?;
            let buffers = [
                self.pipelines.path_curves.view.clone(),
                self.pipelines.path_paints.view.clone(),
            ];
            unsafe {
                devices
                    .device_context
                    .VSSetShaderResources(2, Some(&buffers));
                devices
                    .device_context
                    .PSSetShaderResources(2, Some(&buffers));
            }
        }

        if !scene.underlines.is_empty() {
            self.pipelines.underline_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.underlines,
            )?;
        }

        if !scene.monochrome_sprites.is_empty() {
            self.pipelines.mono_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.monochrome_sprites,
            )?;
        }

        if !scene.subpixel_sprites.is_empty() {
            self.pipelines.subpixel_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.subpixel_sprites,
            )?;
        }

        if !scene.polychrome_sprites.is_empty() {
            self.pipelines.poly_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.polychrome_sprites,
            )?;
        }

        Ok(())
    }

    fn draw_shadows(&mut self, start: usize, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.shadow_pipeline.draw_range(
            &devices.device_context,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            start as u32,
            len as u32,
        )
    }

    fn draw_quads(&mut self, start: usize, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.quad_pipeline.draw_range(
            &devices.device_context,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            start as u32,
            len as u32,
        )
    }

    fn draw_paths(&mut self, tile_range: Range<usize>) -> Result<()> {
        if tile_range.is_empty() {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.path_tile_pipeline.draw_range(
            &devices.device_context,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            tile_range.start as u32,
            tile_range.len() as u32,
        )
    }

    fn draw_underlines(&mut self, start: usize, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.underline_pipeline.draw_range(
            &devices.device_context,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            start as u32,
            len as u32,
        )
    }

    fn draw_monochrome_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = self.atlas.get_texture_view(texture_id) else {
            return Ok(());
        };
        self.pipelines.mono_sprites.draw_range_with_texture(
            &devices.device_context,
            &texture_view,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            slice::from_ref(&self.globals.sampler),
            start as u32,
            len as u32,
        )
    }

    fn draw_subpixel_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = self.atlas.get_texture_view(texture_id) else {
            return Ok(());
        };
        self.pipelines.subpixel_sprites.draw_range_with_texture(
            &devices.device_context,
            &texture_view,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            slice::from_ref(&self.globals.sampler),
            start as u32,
            len as u32,
        )
    }

    fn draw_polychrome_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = self.atlas.get_texture_view(texture_id) else {
            return Ok(());
        };
        self.pipelines.poly_sprites.draw_range_with_texture(
            &devices.device_context,
            &texture_view,
            self.globals
                .batch_params_buffer
                .as_ref()
                .context("batch params buffer missing")?,
            slice::from_ref(&self.globals.sampler),
            start as u32,
            len as u32,
        )
    }

    fn draw_surfaces(
        &mut self,
        surfaces: &[PaintSurface],
        current_depth: f32,
        has_paths: bool,
    ) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?.clone();
        let batch_params_buffer = self
            .globals
            .batch_params_buffer
            .as_ref()
            .context("batch params buffer missing")?
            .clone();

        // Liquid Glass surfaces are pure consumers of the scene below them.
        // Reuse their snapshot until another custom surface mutates the target.
        let mut shared_backdrop: Option<(*mut std::ffi::c_void, *mut std::ffi::c_void, u64)> = None;

        for surface in surfaces {
            match &surface.source {
                WindowsSurfaceSource::Empty => {}
                WindowsSurfaceSource::RgbaFrame(frame) => {
                    let expected_len = (frame.width as usize)
                        .saturating_mul(frame.height as usize)
                        .saturating_mul(4);
                    if frame.width == 0 || frame.height == 0 || frame.pixels.len() < expected_len {
                        continue;
                    }
                    let format = if frame.is_bgra {
                        DXGI_FORMAT_B8G8R8A8_UNORM
                    } else {
                        DXGI_FORMAT_R8G8B8A8_UNORM
                    };
                    let y_srv = ScratchTexture::upload(
                        &mut self.surface_scratch.upload_y,
                        &devices.device,
                        &devices.device_context,
                        frame.width,
                        frame.height,
                        format,
                        &frame.pixels,
                        frame.width * 4,
                    )?;
                    let instance = SurfaceInstance {
                        order: surface.order,
                        mode: 0,
                        opacity: frame.opacity,
                        pad: 0,
                        bounds: surface.bounds,
                        content_mask: surface.content_mask.bounds,
                        corner_radii: surface.corner_radii,
                        uv_origin: frame.uv_origin,
                        uv_size: frame.uv_size,
                    };
                    self.pipelines.surface_pipeline.update_buffer(
                        &devices.device,
                        &devices.device_context,
                        slice::from_ref(&instance),
                    )?;
                    unsafe {
                        devices
                            .device_context
                            .PSSetSamplers(1, Some(slice::from_ref(&self.globals.surface_sampler)));
                        devices
                            .device_context
                            .PSSetShaderResources(0, Some(slice::from_ref(&y_srv)));
                    }
                    self.pipelines.surface_pipeline.draw_range(
                        &devices.device_context,
                        &batch_params_buffer,
                        0,
                        1,
                    )?;
                    // Video/image surfaces write new pixels into the scene, so
                    // a later backdrop consumer must capture the updated target.
                    shared_backdrop = None;
                }
                WindowsSurfaceSource::Nv12Frame(frame) => {
                    if frame.width == 0 || frame.height == 0 {
                        continue;
                    }
                    let y_stride = frame.y_stride.max(frame.width);
                    let uv_width = frame.width.div_ceil(2);
                    let uv_height = frame.height.div_ceil(2);
                    let uv_stride = frame.uv_stride.max(uv_width * 2);
                    let required_y = (y_stride as usize).saturating_mul(frame.height as usize);
                    let required_uv = (uv_stride as usize).saturating_mul(uv_height as usize);
                    if frame.y_plane.len() < required_y || frame.uv_plane.len() < required_uv {
                        continue;
                    }
                    let y_srv = ScratchTexture::upload(
                        &mut self.surface_scratch.upload_y,
                        &devices.device,
                        &devices.device_context,
                        frame.width,
                        frame.height,
                        DXGI_FORMAT_R8_UNORM,
                        &frame.y_plane,
                        y_stride,
                    )?;
                    let uv_srv = ScratchTexture::upload(
                        &mut self.surface_scratch.upload_uv,
                        &devices.device,
                        &devices.device_context,
                        uv_width,
                        uv_height,
                        DXGI_FORMAT_R8G8_UNORM,
                        &frame.uv_plane,
                        uv_stride,
                    )?;
                    let mode = match frame.color_space {
                        SurfaceColorSpace::Bt709 => 1,
                        SurfaceColorSpace::Bt601 => 2,
                    };
                    let instance = SurfaceInstance {
                        order: surface.order,
                        mode,
                        opacity: frame.opacity,
                        pad: 0,
                        bounds: surface.bounds,
                        content_mask: surface.content_mask.bounds,
                        corner_radii: surface.corner_radii,
                        uv_origin: frame.uv_origin,
                        uv_size: frame.uv_size,
                    };
                    self.pipelines.surface_pipeline.update_buffer(
                        &devices.device,
                        &devices.device_context,
                        slice::from_ref(&instance),
                    )?;
                    unsafe {
                        devices
                            .device_context
                            .PSSetSamplers(1, Some(slice::from_ref(&self.globals.surface_sampler)));
                        devices
                            .device_context
                            .PSSetShaderResources(0, Some(slice::from_ref(&y_srv)));
                        devices
                            .device_context
                            .PSSetShaderResources(4, Some(slice::from_ref(&uv_srv)));
                    }
                    self.pipelines.surface_pipeline.draw_range(
                        &devices.device_context,
                        &batch_params_buffer,
                        0,
                        1,
                    )?;
                    unsafe {
                        let empty: [Option<ID3D11ShaderResourceView>; 1] = [None];
                        devices.device_context.PSSetShaderResources(4, Some(&empty));
                    }
                    // NV12 video also mutates the render target and cannot
                    // leave a prior Liquid Glass snapshot live.
                    shared_backdrop = None;
                }
                WindowsSurfaceSource::Custom(custom) => {
                    let share_backdrop = custom.needs_backdrop() && custom.can_share_backdrop();
                    let (backdrop_srv, backdrop_texture, backdrop_frame_id) = if custom
                        .needs_backdrop()
                    {
                        if share_backdrop {
                            if let Some(snapshot) = shared_backdrop {
                                snapshot
                            } else {
                                let (srv, texture) = match self.capture_backdrop_snapshot(&devices) {
                                    Ok(snapshot) => snapshot,
                                    Err(error) if custom.is_optional() => {
                                        log::debug!("Skipping optional backdrop: {error:#}");
                                        continue;
                                    }
                                    Err(error) => return Err(error),
                                };
                                let snapshot = (
                                    srv,
                                    texture,
                                    self.surface_scratch.backdrop_frame_id,
                                );
                                shared_backdrop = Some(snapshot);
                                snapshot
                            }
                        } else {
                            let (srv, texture) = match self.capture_backdrop_snapshot(&devices) {
                                Ok(snapshot) => snapshot,
                                Err(error) if custom.is_optional() => {
                                    log::debug!("Skipping optional backdrop: {error:#}");
                                    continue;
                                }
                                Err(error) => return Err(error),
                            };
                            (srv, texture, self.surface_scratch.backdrop_frame_id)
                        }
                    } else {
                        (std::ptr::null_mut(), std::ptr::null_mut(), 0)
                    };
                    let (rtv_ptr, dsv_ptr) = {
                        let resources = self.resources.as_ref().context("resources missing")?;
                        (
                            resources
                                .render_target_view
                                .as_ref()
                                .map_or(std::ptr::null_mut(), |rtv| rtv.as_raw()),
                            resources
                                .depth_stencil_view
                                .as_ref()
                                .map_or(std::ptr::null_mut(), |dsv| dsv.as_raw()),
                        )
                    };
                    let ctx = Dx11SurfaceContext {
                        device: devices.device.as_raw(),
                        device_context: devices.device_context.as_raw(),
                        render_target_view: rtv_ptr,
                        depth_stencil_view: dsv_ptr,
                        backdrop_srv,
                        backdrop_texture,
                        backdrop_frame_id,
                        viewport_width: self.width,
                        viewport_height: self.height,
                        bounds: surface.bounds,
                        content_mask: surface.content_mask,
                        corner_radii: surface.corner_radii,
                        depth: current_depth,
                    };
                    let result = custom.paint_dx11(&ctx);
                    self.restore_gpui_pipeline_state(&devices, current_depth, has_paths)?;
                    if !share_backdrop {
                        // A non-shareable custom surface may have changed the
                        // render target, so a later Liquid Glass surface needs
                        // a fresh snapshot of the new scene state.
                        shared_backdrop = None;
                    }
                    if custom.is_optional() {
                        if let Err(error) = result {
                            log::debug!("Skipping optional surface: {error:#}");
                        }
                    } else {
                        result?;
                    }
                }
            }
        }
        Ok(())
    }

    fn capture_backdrop_snapshot(
        &mut self,
        devices: &DirectXRendererDevices,
    ) -> Result<(*mut std::ffi::c_void, *mut std::ffi::c_void)> {
        let width = self.width.max(1);
        let height = self.height.max(1);
        if self.surface_scratch.backdrop_texture.is_none()
            || self.surface_scratch.backdrop_size != (width, height)
        {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: RENDER_TARGET_FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex: Option<ID3D11Texture2D> = None;
            unsafe { devices.device.CreateTexture2D(&desc, None, Some(&mut tex)) }?;
            let tex = tex.context("creating backdrop snapshot texture")?;
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            unsafe {
                devices
                    .device
                    .CreateShaderResourceView(&tex, None, Some(&mut srv))
            }?;
            self.surface_scratch.backdrop_texture = Some(tex);
            self.surface_scratch.backdrop_srv = srv;
            self.surface_scratch.backdrop_size = (width, height);
        }

        let empty_srvs: [Option<ID3D11ShaderResourceView>; 5] = Default::default();
        unsafe {
            devices
                .device_context
                .PSSetShaderResources(0, Some(&empty_srvs));
        }

        let resources = self.resources.as_ref().context("resources missing")?;
        let render_target = resources
            .render_target
            .as_ref()
            .context("render target missing")?;
        let backdrop_tex = self
            .surface_scratch
            .backdrop_texture
            .as_ref()
            .context("backdrop texture missing")?;
        unsafe {
            devices
                .device_context
                .CopyResource(backdrop_tex, render_target);
        }
        self.surface_scratch.backdrop_frame_id =
            self.surface_scratch.backdrop_frame_id.wrapping_add(1).max(1);
        let srv_ptr = self
            .surface_scratch
            .backdrop_srv
            .as_ref()
            .map_or(std::ptr::null_mut(), |srv| srv.as_raw());
        Ok((srv_ptr, backdrop_tex.as_raw()))
    }

    fn restore_gpui_pipeline_state(
        &self,
        devices: &DirectXRendererDevices,
        current_depth: f32,
        has_paths: bool,
    ) -> Result<()> {
        let resources = self.resources.as_ref().context("resources missing")?;
        let empty_srvs: [Option<ID3D11ShaderResourceView>; 5] = Default::default();
        let viewport = D3D11_VIEWPORT {
            MinDepth: current_depth,
            MaxDepth: current_depth,
            ..resources.viewport
        };
        unsafe {
            devices
                .device_context
                .PSSetShaderResources(0, Some(&empty_srvs));
            devices
                .device_context
                .VSSetShaderResources(0, Some(&empty_srvs));
            devices.device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
            devices
                .device_context
                .RSSetState(&resources.rasterizer_state);
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)));
            devices
                .device_context
                .VSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            devices
                .device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params_buffer)));
            devices
                .device_context
                .PSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            devices
                .device_context
                .PSSetSamplers(0, Some(slice::from_ref(&self.globals.sampler)));
            if has_paths {
                let path_buffers = [
                    self.pipelines.path_curves.view.clone(),
                    self.pipelines.path_paints.view.clone(),
                ];
                devices
                    .device_context
                    .VSSetShaderResources(2, Some(&path_buffers));
                devices
                    .device_context
                    .PSSetShaderResources(2, Some(&path_buffers));
            }
        }
        Ok(())
    }

    /// Returns the specifications of the GPU used by this renderer.
    pub fn gpu_specs(&self) -> Result<GpuSpecs> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let desc = unsafe { devices.adapter.GetDesc1() }?;
        let is_software_emulated = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let device_name = String::from_utf16_lossy(&desc.Description)
            .trim_matches(char::from(0))
            .to_string();
        let driver_name = match desc.VendorId {
            0x10DE => "NVIDIA Corporation".to_string(),
            0x1002 => "AMD Corporation".to_string(),
            0x8086 => "Intel Corporation".to_string(),
            id => format!("Unknown Vendor (ID: {:#X})", id),
        };
        let driver_version = unsafe { devices.adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .map(|version| {
                format!(
                    "{}.{}.{}.{}",
                    version >> 48,
                    (version >> 32) & 0xFFFF,
                    (version >> 16) & 0xFFFF,
                    version & 0xFFFF
                )
            })
            .context("Failed to get gpu driver info")
            .log_err()
            .unwrap_or("Unknown Driver".to_string());
        Ok(GpuSpecs {
            is_software_emulated,
            device_name,
            driver_name,
            driver_info: driver_version,
        })
    }

    /// Resumes drawing after the scene has been rebuilt with the recovered device.
    pub fn mark_drawable(&mut self) {
        self.skip_draws = false;
    }
}

impl DirectXResources {
    pub fn new(
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
        hwnd: HWND,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        let swap_chain = if disable_direct_composition {
            create_swap_chain(&devices.dxgi_factory, &devices.device, hwnd, width, height)?
        } else {
            create_swap_chain_for_composition(
                &devices.dxgi_factory,
                &devices.device,
                width,
                height,
            )?
        };

        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, &swap_chain, width, height)?;
        let rasterizer_state = set_rasterizer_state(&devices.device, &devices.device_context)?;

        Ok(Self {
            swap_chain,
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            rasterizer_state,
            viewport,
        })
    }

    #[inline]
    fn recreate_resources(
        &mut self,
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, &self.swap_chain, width, height)?;
        self.render_target = Some(render_target);
        self.render_target_view = render_target_view;
        self.depth_stencil_texture = depth_stencil_texture;
        self.depth_stencil_view = depth_stencil_view;
        self.viewport = viewport;
        Ok(())
    }
}

impl DirectXRenderPipelines {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let shadow_pipeline = PipelineState::new(
            device,
            "shadow_pipeline",
            ShaderModule::Shadow,
            4,
            create_blend_state(device)?,
        )?;
        let quad_pipeline = PipelineState::new(
            device,
            "quad_pipeline",
            ShaderModule::Quad,
            64,
            create_blend_state(device)?,
        )?;
        let path_tile_pipeline = PipelineState::new(
            device,
            "path_tile_pipeline",
            ShaderModule::PathTile,
            64,
            create_blend_state(device)?,
        )?;
        let path_curves = StructuredBuffer::new(device, "path_curves", 256)?;
        let path_paints = StructuredBuffer::new(device, "path_paints", 64)?;
        let underline_pipeline = PipelineState::new(
            device,
            "underline_pipeline",
            ShaderModule::Underline,
            4,
            create_blend_state(device)?,
        )?;
        let mono_sprites = PipelineState::new(
            device,
            "monochrome_sprite_pipeline",
            ShaderModule::MonochromeSprite,
            512,
            create_blend_state(device)?,
        )?;
        let subpixel_sprites = PipelineState::new(
            device,
            "subpixel_sprite_pipeline",
            ShaderModule::SubpixelSprite,
            512,
            create_blend_state_for_subpixel_rendering(device)?,
        )?;
        let poly_sprites = PipelineState::new(
            device,
            "polychrome_sprite_pipeline",
            ShaderModule::PolychromeSprite,
            16,
            create_blend_state(device)?,
        )?;
        let surface_pipeline = PipelineState::new(
            device,
            "surface_pipeline",
            ShaderModule::Surface,
            8,
            create_blend_state(device)?,
        )?;
        let opaque_quad_pipeline = OpaqueQuadPipeline::new(device)?;

        Ok(Self {
            shadow_pipeline,
            quad_pipeline,
            opaque_quad_pipeline,
            path_tile_pipeline,
            path_curves,
            path_paints,
            underline_pipeline,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
            surface_pipeline,
        })
    }
}

impl DirectComposition {
    pub fn new(dxgi_device: &IDXGIDevice, hwnd: HWND) -> Result<Self> {
        let comp_device = get_comp_device(dxgi_device)?;
        let comp_target = unsafe { comp_device.CreateTargetForHwnd(hwnd, false) }?;
        let comp_visual = unsafe { comp_device.CreateVisual() }?;

        Ok(Self {
            comp_device,
            comp_target,
            comp_visual,
        })
    }

    pub fn set_swap_chain(&self, swap_chain: &IDXGISwapChain1) -> Result<()> {
        unsafe {
            self.comp_visual.SetContent(swap_chain)?;
            self.comp_target.SetRoot(&self.comp_visual)?;
            self.comp_device.Commit()?;
        }
        Ok(())
    }
}

impl DirectXGlobalElements {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let global_params_buffer = create_constant_buffer::<GlobalParams>(device)?;
        let batch_params_buffer = create_constant_buffer::<BatchParams>(device)?;

        let sampler = unsafe {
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
                MaxLOD: D3D11_FLOAT32_MAX,
            };
            let mut output = None;
            device.CreateSamplerState(&desc, Some(&mut output))?;
            output
        };

        let surface_sampler = unsafe {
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
                MaxLOD: D3D11_FLOAT32_MAX,
            };
            let mut output = None;
            device.CreateSamplerState(&desc, Some(&mut output))?;
            output
        };

        Ok(Self {
            global_params_buffer,
            batch_params_buffer,
            sampler,
            surface_sampler,
        })
    }
}

#[derive(Debug, Default)]
#[repr(C)]
struct GlobalParams {
    gamma_ratios: [f32; 4],
    viewport_size: [f32; 2],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    depth_scale: f32,
    opaque_prepass: u32,
    _pad: u32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(16))]
struct BatchParams {
    start_index: u32,
    _padding: [u32; 3],
}

struct StructuredBuffer<T> {
    label: &'static str,
    buffer: ID3D11Buffer,
    capacity: usize,
    view: Option<ID3D11ShaderResourceView>,
    _marker: std::marker::PhantomData<T>,
}

impl<T> StructuredBuffer<T> {
    fn new(device: &ID3D11Device, label: &'static str, capacity: usize) -> Result<Self> {
        let buffer = create_buffer(device, std::mem::size_of::<T>(), capacity)?;
        let view = create_buffer_view(device, &buffer)?;
        Ok(StructuredBuffer {
            label,
            buffer,
            capacity,
            view,
            _marker: std::marker::PhantomData,
        })
    }

    fn write(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        self.ensure_capacity(device, data.len())?;
        update_buffer(device_context, &self.buffer, data)
    }

    fn ensure_capacity(&mut self, device: &ID3D11Device, len: usize) -> Result<()> {
        if self.capacity < len {
            let element_size = std::mem::size_of::<T>().max(1);
            let required_size = len.checked_mul(element_size);
            anyhow::ensure!(
                required_size.is_some_and(|size| size <= MAX_INSTANCE_BUFFER_SIZE),
                "{} buffer needs {len} elements of {element_size} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE} bytes",
                self.label
            );
            let new_capacity = len
                .next_power_of_two()
                .min(MAX_INSTANCE_BUFFER_SIZE / element_size);
            log::debug!(
                "Updating {} buffer size from {} to {}",
                self.label,
                self.capacity,
                new_capacity
            );
            let buffer = create_buffer(device, std::mem::size_of::<T>(), new_capacity)?;
            let view = create_buffer_view(device, &buffer)?;
            self.buffer = buffer;
            self.view = view;
            self.capacity = new_capacity;
        }
        Ok(())
    }
}

struct PipelineState<T> {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    instances: StructuredBuffer<T>,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl<T> PipelineState<T> {
    fn new(
        device: &ID3D11Device,
        label: &'static str,
        shader_module: ShaderModule,
        buffer_size: usize,
        blend_state: ID3D11BlendState,
    ) -> Result<Self> {
        let vertex =
            create_vertex_shader(device, shader_bytes(shader_module, ShaderStage::Vertex)?)?;
        let fragment =
            create_fragment_shader(device, shader_bytes(shader_module, ShaderStage::Fragment)?)?;

        Ok(PipelineState {
            vertex,
            fragment,
            instances: StructuredBuffer::new(device, label, buffer_size)?,
            blend_state,
            depth_stencil_state: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ZERO)?,
        })
    }

    fn update_buffer(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        self.instances.write(device, device_context, data)
    }

    fn draw_range(
        &self,
        device_context: &ID3D11DeviceContext,
        batch_params_buffer: &ID3D11Buffer,
        first_instance: u32,
        instance_count: u32,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        update_batch_start(device_context, batch_params_buffer, first_instance)?;
        set_pipeline_state(
            device_context,
            slice::from_ref(&self.instances.view),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend_state,
            &self.depth_stencil_state,
        );
        unsafe {
            device_context.DrawInstanced(4, instance_count, 0, 0);
        }
        Ok(())
    }

    fn draw_range_with_texture(
        &self,
        device_context: &ID3D11DeviceContext,
        texture: &[Option<ID3D11ShaderResourceView>],
        batch_params_buffer: &ID3D11Buffer,
        sampler: &[Option<ID3D11SamplerState>],
        first_instance: u32,
        instance_count: u32,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        update_batch_start(device_context, batch_params_buffer, first_instance)?;
        set_pipeline_state(
            device_context,
            slice::from_ref(&self.instances.view),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend_state,
            &self.depth_stencil_state,
        );
        unsafe {
            device_context.PSSetSamplers(0, Some(sampler));
            device_context.VSSetShaderResources(0, Some(texture));
            device_context.PSSetShaderResources(0, Some(texture));
            device_context.DrawInstanced(4, instance_count, 0, 0);
            let unbound = [None];
            device_context.VSSetShaderResources(0, Some(&unbound));
            device_context.PSSetShaderResources(0, Some(&unbound));
        }
        Ok(())
    }

    fn ensure_range(&self, first_instance: u32, instance_count: u32) -> Result<()> {
        anyhow::ensure!(
            first_instance as usize + instance_count as usize <= self.instances.capacity,
            "DirectX instance range exceeds the {} buffer",
            self.instances.label
        );
        Ok(())
    }
}

/// Draws opaque rectangles ahead of everything else, writing depth so that
/// later passes skip the pixels they cover.
struct OpaqueQuadPipeline {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl OpaqueQuadPipeline {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex = create_vertex_shader(
            device,
            shader_bytes(ShaderModule::OpaqueQuad, ShaderStage::Vertex)?,
        )?;
        let fragment = create_fragment_shader(
            device,
            shader_bytes(ShaderModule::OpaqueQuad, ShaderStage::Fragment)?,
        )?;
        Ok(OpaqueQuadPipeline {
            vertex,
            fragment,
            blend_state: create_opaque_blend_state(device)?,
            depth_stencil_state: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ALL)?,
        })
    }

    /// Draws every quad, last first. The vertex shader drops all but opaque
    /// rectangles.
    fn draw(
        &self,
        device_context: &ID3D11DeviceContext,
        quad_pipeline: &PipelineState<Quad>,
        batch_params_buffer: &ID3D11Buffer,
        quad_count: u32,
    ) -> Result<()> {
        if quad_count == 0 {
            return Ok(());
        }
        quad_pipeline.ensure_range(0, quad_count)?;
        // Drawing front to back lets the depth test skip pixels that a later
        // quad already covers.
        update_batch_start(device_context, batch_params_buffer, quad_count - 1)?;
        set_pipeline_state(
            device_context,
            slice::from_ref(&quad_pipeline.instances.view),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend_state,
            &self.depth_stencil_state,
        );
        unsafe { device_context.DrawInstanced(4, quad_count, 0, 0) };
        Ok(())
    }
}

impl Drop for D3D11Renderer {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        if let Some(devices) = &self.devices {
            report_live_objects(&devices.device).ok();
        }
    }
}

#[inline]
fn get_comp_device(dxgi_device: &IDXGIDevice) -> Result<IDCompositionDevice> {
    Ok(unsafe { DCompositionCreateDevice(dxgi_device)? })
}

fn create_swap_chain_for_composition(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: BUFFER_COUNT as u32,
        // Composition SwapChains only support the DXGI_SCALING_STRETCH Scaling.
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: 0,
    };
    Ok(unsafe { dxgi_factory.CreateSwapChainForComposition(device, &desc, None)? })
}

fn create_swap_chain(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    use windows::Win32::Graphics::Dxgi::DXGI_MWA_NO_ALT_ENTER;

    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: BUFFER_COUNT as u32,
        Scaling: DXGI_SCALING_NONE,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    let swap_chain =
        unsafe { dxgi_factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None) }?;
    unsafe { dxgi_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) }?;
    Ok(swap_chain)
}

#[inline]
fn create_resources(
    devices: &DirectXRendererDevices,
    swap_chain: &IDXGISwapChain1,
    width: u32,
    height: u32,
) -> Result<(
    ID3D11Texture2D,
    Option<ID3D11RenderTargetView>,
    ID3D11Texture2D,
    Option<ID3D11DepthStencilView>,
    D3D11_VIEWPORT,
)> {
    let (render_target, render_target_view) =
        create_render_target_and_its_view(swap_chain, &devices.device)?;
    let (depth_stencil_texture, depth_stencil_view) =
        create_depth_stencil_texture_and_view(&devices.device, width, height)?;
    let viewport = set_viewport(&devices.device_context, width as f32, height as f32);
    Ok((
        render_target,
        render_target_view,
        depth_stencil_texture,
        depth_stencil_view,
        viewport,
    ))
}

#[inline]
fn create_render_target_and_its_view(
    swap_chain: &IDXGISwapChain1,
    device: &ID3D11Device,
) -> Result<(ID3D11Texture2D, Option<ID3D11RenderTargetView>)> {
    let render_target: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }?;
    let mut render_target_view = None;
    unsafe { device.CreateRenderTargetView(&render_target, None, Some(&mut render_target_view))? };
    Ok((render_target, render_target_view))
}

#[inline]
fn set_viewport(device_context: &ID3D11DeviceContext, width: f32, height: f32) -> D3D11_VIEWPORT {
    let viewport = [D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width,
        Height: height,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }];
    unsafe { device_context.RSSetViewports(Some(&viewport)) };
    viewport[0]
}

#[inline]
fn create_depth_stencil_texture_and_view(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, Option<ID3D11DepthStencilView>)> {
    let texture = unsafe {
        let mut output = None;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        device.CreateTexture2D(&desc, None, Some(&mut output))?;
        output.unwrap()
    };
    let mut view = None;
    unsafe { device.CreateDepthStencilView(&texture, None, Some(&mut view))? };
    Ok((texture, view))
}

#[inline]
fn set_rasterizer_state(
    device: &ID3D11Device,
    device_context: &ID3D11DeviceContext,
) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: false.into(),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: true.into(),
        ScissorEnable: false.into(),
        MultisampleEnable: true.into(),
        AntialiasedLineEnable: false.into(),
    };
    let rasterizer_state = unsafe {
        let mut state = None;
        device.CreateRasterizerState(&desc, Some(&mut state))?;
        state.unwrap()
    };
    unsafe { device_context.RSSetState(&rasterizer_state) };
    Ok(rasterizer_state)
}

// https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_blend_desc
#[inline]
fn create_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_opaque_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = false.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_depth_stencil_state(
    device: &ID3D11Device,
    write_mask: D3D11_DEPTH_WRITE_MASK,
) -> Result<ID3D11DepthStencilState> {
    let stencil_op = D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
        StencilPassOp: D3D11_STENCIL_OP_KEEP,
        StencilFunc: D3D11_COMPARISON_ALWAYS,
    };
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: true.into(),
        DepthWriteMask: write_mask,
        DepthFunc: D3D11_COMPARISON_GREATER,
        StencilEnable: false.into(),
        StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8,
        StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8,
        FrontFace: stencil_op,
        BackFace: stencil_op,
    };
    unsafe {
        let mut state = None;
        device.CreateDepthStencilState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_blend_state_for_subpixel_rendering(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC1_COLOR;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC1_COLOR;
    // It does not make sense to draw transparent subpixel-rendered text, since it cannot be meaningfully alpha-blended onto anything else.
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask =
        D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 & !D3D11_COLOR_WRITE_ENABLE_ALPHA.0 as u8;

    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_vertex_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11VertexShader> {
    unsafe {
        let mut shader = None;
        device.CreateVertexShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_fragment_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11PixelShader> {
    unsafe {
        let mut shader = None;
        device.CreatePixelShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_constant_buffer<T>(device: &ID3D11Device) -> Result<Option<ID3D11Buffer>> {
    const { assert!(std::mem::size_of::<T>() != 0 && std::mem::size_of::<T>().is_multiple_of(16)) };
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer)
}

#[inline]
fn create_buffer(
    device: &ID3D11Device,
    element_size: usize,
    buffer_size: usize,
) -> Result<ID3D11Buffer> {
    let byte_width = element_size
        .checked_mul(buffer_size)
        .and_then(|size| u32::try_from(size).ok())
        .context("structured buffer size overflows u32")?;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
        StructureByteStride: u32::try_from(element_size)
            .context("structured buffer stride overflows u32")?,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer.unwrap())
}

#[inline]
fn create_buffer_view(
    device: &ID3D11Device,
    buffer: &ID3D11Buffer,
) -> Result<Option<ID3D11ShaderResourceView>> {
    let mut view = None;
    unsafe { device.CreateShaderResourceView(buffer, None, Some(&mut view)) }?;
    Ok(view)
}

#[inline]
fn update_buffer<T>(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    data: &[T],
) -> Result<()> {
    unsafe {
        let mut dest = std::mem::zeroed();
        device_context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut dest))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), dest.pData as _, data.len());
        device_context.Unmap(buffer, 0);
    }
    Ok(())
}

#[inline]
fn update_batch_start(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    first_instance: u32,
) -> Result<()> {
    update_buffer(
        device_context,
        buffer,
        &[BatchParams {
            start_index: first_instance,
            _padding: [0; 3],
        }],
    )
}

#[inline]
fn set_pipeline_state(
    device_context: &ID3D11DeviceContext,
    buffer_view: &[Option<ID3D11ShaderResourceView>],
    topology: D3D_PRIMITIVE_TOPOLOGY,
    vertex_shader: &ID3D11VertexShader,
    fragment_shader: &ID3D11PixelShader,
    blend_state: &ID3D11BlendState,
    depth_stencil_state: &ID3D11DepthStencilState,
) {
    unsafe {
        device_context.VSSetShaderResources(1, Some(buffer_view));
        device_context.PSSetShaderResources(1, Some(buffer_view));
        device_context.IASetPrimitiveTopology(topology);
        device_context.VSSetShader(vertex_shader, None);
        device_context.PSSetShader(fragment_shader, None);
        device_context.OMSetBlendState(blend_state, None, 0xFFFFFFFF);
        device_context.OMSetDepthStencilState(depth_stencil_state, 0);
    }
}

#[cfg(debug_assertions)]
fn report_live_objects(device: &ID3D11Device) -> Result<()> {
    let debug_device: ID3D11Debug = device.cast()?;
    unsafe {
        debug_device.ReportLiveDeviceObjects(D3D11_RLDO_DETAIL)?;
    }
    Ok(())
}

const BUFFER_COUNT: usize = 3;

pub(crate) mod shader_resources {
    use anyhow::Result;

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderModule {
        Quad,
        OpaqueQuad,
        Shadow,
        Underline,
        PathTile,
        MonochromeSprite,
        SubpixelSprite,
        PolychromeSprite,
        Surface,
    }

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderStage {
        Vertex,
        Fragment,
    }

    macro_rules! compiled_shader {
        ($name:literal) => {
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
        };
    }

    pub(crate) fn shader_bytes(module: ShaderModule, stage: ShaderStage) -> Result<&'static [u8]> {
        let bytes: &'static [u8] = match (module, stage) {
            (ShaderModule::Surface, ShaderStage::Vertex) => compiled_shader!("surface_vs"),
            (ShaderModule::Surface, ShaderStage::Fragment) => compiled_shader!("surface_ps"),
            (ShaderModule::Quad, ShaderStage::Vertex) => compiled_shader!("quad_vs"),
            (ShaderModule::Quad, ShaderStage::Fragment) => compiled_shader!("quad_ps"),
            (ShaderModule::OpaqueQuad, ShaderStage::Vertex) => compiled_shader!("opaque_quad_vs"),
            (ShaderModule::OpaqueQuad, ShaderStage::Fragment) => compiled_shader!("opaque_quad_ps"),
            (ShaderModule::Shadow, ShaderStage::Vertex) => compiled_shader!("shadow_vs"),
            (ShaderModule::Shadow, ShaderStage::Fragment) => compiled_shader!("shadow_ps"),
            (ShaderModule::Underline, ShaderStage::Vertex) => compiled_shader!("underline_vs"),
            (ShaderModule::Underline, ShaderStage::Fragment) => compiled_shader!("underline_ps"),
            (ShaderModule::PathTile, ShaderStage::Vertex) => compiled_shader!("path_tile_vs"),
            (ShaderModule::PathTile, ShaderStage::Fragment) => compiled_shader!("path_tile_ps"),
            (ShaderModule::MonochromeSprite, ShaderStage::Vertex) => {
                compiled_shader!("monochrome_sprite_vs")
            }
            (ShaderModule::MonochromeSprite, ShaderStage::Fragment) => {
                compiled_shader!("monochrome_sprite_ps")
            }
            (ShaderModule::SubpixelSprite, ShaderStage::Vertex) => {
                compiled_shader!("subpixel_sprite_vs")
            }
            (ShaderModule::SubpixelSprite, ShaderStage::Fragment) => {
                compiled_shader!("subpixel_sprite_ps")
            }
            (ShaderModule::PolychromeSprite, ShaderStage::Vertex) => {
                compiled_shader!("polychrome_sprite_vs")
            }
            (ShaderModule::PolychromeSprite, ShaderStage::Fragment) => {
                compiled_shader!("polychrome_sprite_ps")
            }
        };
        // The build script emits empty placeholders when it cannot run fxc.exe.
        anyhow::ensure!(
            !bytes.is_empty(),
            "gpui_renderer_d3d11 was built without compiled shaders; see build.rs"
        );
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        AtlasKey, AtlasTile, ContentMask, FontId, GlyphId, Hsla, Point, RenderGlyphParams,
        SpriteAnimationId, TransformationMatrix, px,
    };
    use std::borrow::Cow;
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_WARP,
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_USAGE_STAGING,
                D3D11CreateDevice,
            },
        },
    };

    const TARGET: usize = 48;
    const GLYPH: i32 = 16;

    /// Draws glyph sprites with the shipped shaders into a texture.
    struct GlyphCanvas {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        atlas: DirectXAtlas,
        globals: DirectXGlobalElements,
        pipelines: DirectXRenderPipelines,
        target: ID3D11Texture2D,
        view: Option<ID3D11RenderTargetView>,
    }

    impl GlyphCanvas {
        fn new() -> Option<Self> {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            }
            .ok()?;
            let (device, context) = (device?, context?);
            let target = Self::texture(&device, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0, 0);
            let mut view = None;
            unsafe { device.CreateRenderTargetView(&target, None, Some(&mut view)) }.unwrap();
            Some(Self {
                atlas: DirectXAtlas::new(&device, &context),
                globals: DirectXGlobalElements::new(&device).unwrap(),
                pipelines: DirectXRenderPipelines::new(&device).unwrap(),
                device,
                context,
                target,
                view,
            })
        }

        fn texture(
            device: &ID3D11Device,
            usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE,
            bind: i32,
            cpu_access: i32,
        ) -> ID3D11Texture2D {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: TARGET as u32,
                Height: TARGET as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: RENDER_TARGET_FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: usage,
                BindFlags: bind as u32,
                CPUAccessFlags: cpu_access as u32,
                MiscFlags: 0,
            };
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.unwrap();
            texture.unwrap()
        }

        fn insert(&self, id: u32, subpixel: bool, coverage: impl Fn(i32, i32) -> u8) -> AtlasTile {
            let key = AtlasKey::Glyph(RenderGlyphParams {
                font_id: FontId(0),
                glyph_id: GlyphId(id),
                font_size: px(16.),
                subpixel_variant: Point::default(),
                scale_factor: 1.,
                is_emoji: false,
                subpixel_rendering: subpixel,
                dilation: 0,
            });
            let channels = if subpixel { 4 } else { 1 };
            let bytes: Vec<u8> = (0..GLYPH)
                .flat_map(|y| (0..GLYPH).map(move |x| (x, y)))
                .flat_map(|(x, y)| std::iter::repeat_n(coverage(x, y), channels))
                .collect();
            let size = gpui::size(DevicePixels(GLYPH), DevicePixels(GLYPH));
            self.atlas
                .get_or_insert_with(key, &mut || Ok(Some((size, Cow::Borrowed(&bytes)))))
                .unwrap()
                .unwrap()
        }

        /// A glyph whose neighbors on every side of the atlas have the given coverage.
        fn surrounded(&self, subpixel: bool, glyph: impl Fn(i32, i32) -> u8, around: u8) -> AtlasTile {
            let tiles: Vec<_> = (0..4096)
                .map(|id| match id {
                    2000 => self.insert(id, subpixel, &glyph),
                    _ => self.insert(id, subpixel, |_, _| around),
                })
                .collect();
            let tile = tiles[2000];
            for (x, y) in [(-GLYPH, 0), (GLYPH, 0), (0, -GLYPH), (0, GLYPH)] {
                let origin = tile.bounds.origin + gpui::point(DevicePixels(x), DevicePixels(y));
                assert!(
                    tiles.iter().any(|other| {
                        other.texture_id == tile.texture_id && other.bounds.origin == origin
                    }),
                    "the glyph should have neighbors in the atlas"
                );
            }
            tile
        }

        /// Draws white glyph coverage on black and returns the red, green and blue rows.
        fn draw(&mut self, tile: AtlasTile, origin: f32, zoom: f32) -> Vec<[u8; 3]> {
            let full = Bounds::new(
                gpui::point(ScaledPixels::from(0.), ScaledPixels::from(0.)),
                gpui::size(
                    ScaledPixels::from(TARGET as f32),
                    ScaledPixels::from(TARGET as f32),
                ),
            );
            let bounds = Bounds::new(
                gpui::point(ScaledPixels::from(origin), ScaledPixels::from(origin)),
                tile.bounds.size.map(|side| ScaledPixels::from(side) * zoom),
            );
            let globals = GlobalParams {
                viewport_size: [TARGET as f32; 2],
                ..Default::default()
            };
            update_buffer(
                &self.context,
                self.globals.global_params_buffer.as_ref().unwrap(),
                &[globals],
            )
            .unwrap();
            let viewport = D3D11_VIEWPORT {
                TopLeftX: 0.,
                TopLeftY: 0.,
                Width: TARGET as f32,
                Height: TARGET as f32,
                MinDepth: 0.,
                MaxDepth: 1.,
            };
            let params = slice::from_ref(&self.globals.global_params_buffer);
            let batch = slice::from_ref(&self.globals.batch_params_buffer);
            unsafe {
                self.context
                    .ClearRenderTargetView(self.view.as_ref().unwrap(), &[0., 0., 0., 1.]);
                self.context
                    .OMSetRenderTargets(Some(slice::from_ref(&self.view)), None);
                self.context.RSSetViewports(Some(&[viewport]));
                self.context.VSSetConstantBuffers(0, Some(params));
                self.context.VSSetConstantBuffers(1, Some(batch));
                self.context.PSSetConstantBuffers(0, Some(params));
            }
            let texture = self.atlas.get_texture_view(tile.texture_id).unwrap();
            let batch = self.globals.batch_params_buffer.as_ref().unwrap();
            let sampler = slice::from_ref(&self.globals.sampler);
            if tile.texture_id.kind == gpui::AtlasTextureKind::Subpixel {
                let sprite = SubpixelSprite {
                    order: 0,
                    pad: 0,
                    tile,
                    bounds,
                    content_mask: ContentMask { bounds: full },
                    color: Hsla::white(),
                    transformation: TransformationMatrix::unit(),
                    opacity_ramp: [0.; 4],
                };
                let pipeline = &mut self.pipelines.subpixel_sprites;
                pipeline
                    .update_buffer(&self.device, &self.context, &[sprite])
                    .unwrap();
                pipeline
                    .draw_range_with_texture(&self.context, &texture, batch, sampler, 0, 1)
                    .unwrap();
            } else {
                let sprite = MonochromeSprite {
                    order: 0,
                    animation: SpriteAnimationId::NONE,
                    tile,
                    bounds,
                    content_mask: ContentMask { bounds: full },
                    color: Hsla::white(),
                    transformation: TransformationMatrix::unit(),
                    opacity_ramp: [0.; 4],
                };
                let pipeline = &mut self.pipelines.mono_sprites;
                pipeline
                    .update_buffer(&self.device, &self.context, &[sprite])
                    .unwrap();
                pipeline
                    .draw_range_with_texture(&self.context, &texture, batch, sampler, 0, 1)
                    .unwrap();
            }
            self.read()
        }

        fn read(&self) -> Vec<[u8; 3]> {
            let staging =
                Self::texture(&self.device, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe {
                self.context.CopyResource(&staging, &self.target);
                self.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .unwrap();
                let pixels = (0..TARGET)
                    .flat_map(|y| (0..TARGET).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let pixel = mapped
                            .pData
                            .cast::<u8>()
                            .add(y * mapped.RowPitch as usize + x * 4);
                        [*pixel.add(2), *pixel.add(1), *pixel]
                    })
                    .collect();
                self.context.Unmap(&staging, 0);
                pixels
            }
        }
    }

    /// Placements a word takes while it is sung: the row's spring and a held word's growth.
    const PLACEMENTS: [(f32, f32); 6] = [
        (10., 0.97),
        (10.25, 1.),
        (10., 1.02),
        (10.5, 1.035),
        (10.4, 1.3),
        (10., 2.),
    ];

    #[test]
    fn scaled_glyphs_do_not_show_their_atlas_neighbors() {
        let Some(mut canvas) = GlyphCanvas::new() else {
            return;
        };
        for subpixel in [false, true] {
            let blank = canvas.surrounded(subpixel, |_, _| 0, 255);
            for (origin, zoom) in PLACEMENTS {
                let brightest = canvas
                    .draw(blank, origin, zoom)
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap();
                assert_eq!(
                    brightest, 0,
                    "subpixel: {subpixel}, origin: {origin}, zoom: {zoom}"
                );
            }
        }
    }

    #[test]
    fn unscaled_glyphs_keep_their_exact_coverage() {
        let Some(mut canvas) = GlyphCanvas::new() else {
            return;
        };
        let coverage = |x: i32, y: i32| (255 - x * 9 - y * 7) as u8;
        for subpixel in [false, true] {
            let glyph = canvas.surrounded(subpixel, coverage, 0);
            let pixels = canvas.draw(glyph, 10., 1.);
            for (index, pixel) in pixels.into_iter().enumerate() {
                let (x, y) = ((index % TARGET) as i32 - 10, (index / TARGET) as i32 - 10);
                let inside = (0..GLYPH).contains(&x) && (0..GLYPH).contains(&y);
                let expected = if inside { coverage(x, y) } else { 0 };
                assert!(
                    pixel.iter().all(|channel| channel.abs_diff(expected) <= 1),
                    "subpixel: {subpixel}, ({x}, {y}) was {pixel:?}, expected {expected}"
                );
            }
        }
    }
}
