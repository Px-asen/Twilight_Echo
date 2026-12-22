//! Runs the passes of [`gpui::BackdropPlan`].
//!
//! `backdrop.metal` is generated from the shaders of `gpui_renderer_wgpu`. See
//! "Backdrop effects" in patches/gpui-0.3.0/README.md.

use anyhow::{Context as _, Result};
use gpui::{
    BACKDROP_SAMPLE_SIZE, BackdropFrame, BackdropPass, BackdropPlan, BackdropSample,
    BackdropShader, BackdropTexture, BackdropUniforms, scratch_texture_size,
};
use objc2::{Message, rc::Retained, runtime::ProtocolObject};
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder,
    MTLCompareFunction, MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice, MTLLibrary,
    MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState,
    MTLResourceOptions, MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage, MTLViewport,
};
use std::{ptr, slice};

/// Textures of every GPU that runs Metal can be at least this large.
const MAX_TEXTURE_SIZE: u32 = 16384;

const SAMPLE_BYTES_PER_ROW: usize = BACKDROP_SAMPLE_SIZE as usize * 4;
const SAMPLE_BYTES: usize = SAMPLE_BYTES_PER_ROW * BACKDROP_SAMPLE_SIZE as usize;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

pub(crate) struct BackdropRenderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    pipelines: [Retained<ProtocolObject<dyn MTLRenderPipelineState>>; BackdropShader::ALL.len()],
    /// Draws into the frame without regard to its depth buffer.
    depth_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    scratch: [Option<Texture>; BackdropTexture::COUNT],
    sample: Option<Texture>,
}

impl BackdropRenderer {
    pub fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        library: &ProtocolObject<dyn MTLLibrary>,
    ) -> Result<Self> {
        let pipelines = BackdropShader::ALL
            .map(|shader| build_pipeline_state(device, library, shader))
            .into_iter()
            .collect::<Result<Vec<_>>>()?;
        let descriptor = MTLDepthStencilDescriptor::new();
        descriptor.setDepthCompareFunction(MTLCompareFunction::Always);
        descriptor.setDepthWriteEnabled(false);
        let depth_state = device
            .newDepthStencilStateWithDescriptor(&descriptor)
            .context("creating backdrop depth stencil state")?;
        Ok(Self {
            device: device.retain(),
            pipelines: pipelines
                .try_into()
                .ok()
                .context("building one pipeline per backdrop shader")?,
            depth_state,
            scratch: [const { None }; BackdropTexture::COUNT],
            sample: None,
        })
    }

    /// Releases what a scene without backdrop surfaces has no use for. Frames
    /// in flight keep the textures they use.
    pub fn release_textures(&mut self) {
        self.scratch = [const { None }; BackdropTexture::COUNT];
        self.sample = None;
    }

    /// Makes room for every pass of the frame.
    pub fn prepare(&mut self, frame: &BackdropFrame) -> Result<()> {
        for (slot, needed) in self.scratch.iter_mut().zip(frame.scratch_sizes()) {
            let current = slot.as_ref().map_or([0; 2], |texture| {
                [texture.width() as u32, texture.height() as u32]
            });
            let Some(size) = scratch_texture_size(current, needed, MAX_TEXTURE_SIZE) else {
                continue;
            };
            *slot = if size == [0; 2] {
                None
            } else {
                Some(new_texture(&self.device, size, MTLPixelFormat::BGRA8Unorm)?)
            };
        }
        Ok(())
    }

    /// Copies the pixels below a surface out of `target` and filters them. The
    /// returned readback can be read once the command buffer has completed.
    pub fn encode_scratch_passes(
        &mut self,
        plan: &mut BackdropPlan,
        target: &ProtocolObject<dyn MTLTexture>,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<Option<SampleReadback>> {
        let capture = self.texture(BackdropTexture::CAPTURE)?;
        let blit = command_buffer
            .blitCommandEncoder()
            .context("creating backdrop capture encoder")?;
        // SAFETY: The planned region lies within the frame and the capture was
        // made at least that large. Both have the same pixel format.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                target,
                0,
                0,
                MTLOrigin {
                    x: plan.capture.x as usize,
                    y: plan.capture.y as usize,
                    z: 0,
                },
                MTLSize {
                    width: plan.capture.width as usize,
                    height: plan.capture.height as usize,
                    depth: 1,
                },
                capture,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
        }
        blit.endEncoding();

        for (target, pass) in &plan.passes {
            self.encode_pass(command_buffer, self.texture(*target)?, pass)?;
        }

        let Some((pass, sample)) = plan.sample.take() else {
            return Ok(None);
        };
        if self.sample.is_none() {
            self.sample = Some(new_texture(
                &self.device,
                [BACKDROP_SAMPLE_SIZE; 2],
                MTLPixelFormat::RGBA8Unorm,
            )?);
        }
        let texture = self.sample.as_deref().context("retrieving sample texture")?;
        self.encode_pass(command_buffer, texture, &pass)?;
        let buffer = self
            .device
            .newBufferWithLength_options(SAMPLE_BYTES, MTLResourceOptions::StorageModeShared)
            .context("allocating backdrop sample buffer")?;
        let blit = command_buffer
            .blitCommandEncoder()
            .context("creating backdrop sample encoder")?;
        // SAFETY: The buffer holds exactly the texture's rows.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                texture,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width: BACKDROP_SAMPLE_SIZE as usize,
                    height: BACKDROP_SAMPLE_SIZE as usize,
                    depth: 1,
                },
                &buffer,
                0,
                SAMPLE_BYTES_PER_ROW,
                SAMPLE_BYTES,
            );
        }
        blit.endEncoding();
        Ok(Some(SampleReadback { buffer, sample }))
    }

    /// Draws a surface into the frame, after its scratch passes. This uses the
    /// encoder's first vertex buffer slot and its depth state.
    pub fn draw_composite(
        &self,
        plan: &BackdropPlan,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) -> Result<()> {
        encoder.setDepthStencilState(Some(&self.depth_state));
        self.draw(encoder, &plan.composite)
    }

    fn encode_pass(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        target: &ProtocolObject<dyn MTLTexture>,
        pass: &BackdropPass,
    ) -> Result<()> {
        let descriptor = MTLRenderPassDescriptor::new();
        // SAFETY: Index zero is within the render pass's color attachment array.
        let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(target));
        attachment.setLoadAction(MTLLoadAction::Clear);
        attachment.setClearColor(MTLClearColor {
            red: 0.,
            green: 0.,
            blue: 0.,
            alpha: 0.,
        });
        attachment.setStoreAction(MTLStoreAction::Store);
        let encoder = command_buffer
            .renderCommandEncoderWithDescriptor(&descriptor)
            .context("creating backdrop pass encoder")?;
        encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(pass.size[0]),
            height: f64::from(pass.size[1]),
            znear: 0.0,
            zfar: 1.0,
        });
        // End the encoder even on failure. Releasing an open one is an error.
        let result = self.draw(&encoder, pass);
        encoder.endEncoding();
        result
    }

    fn draw(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        pass: &BackdropPass,
    ) -> Result<()> {
        let source = self.texture(pass.source)?;
        let capture = self.texture(BackdropTexture::CAPTURE)?;
        encoder.setRenderPipelineState(&self.pipelines[pass.shader.index()]);
        let uniforms = ptr::NonNull::from(&pass.uniforms).cast();
        // SAFETY: Metal copies the uniforms, which match the shaders' parameter
        // block. The slots are the ones the shaders are generated with, and the
        // encoder retains the textures.
        unsafe {
            encoder.setVertexBytes_length_atIndex(uniforms, size_of::<BackdropUniforms>(), 0);
            encoder.setFragmentBytes_length_atIndex(uniforms, size_of::<BackdropUniforms>(), 0);
            encoder.setFragmentTexture_atIndex(Some(source), 0);
            encoder.setFragmentTexture_atIndex(Some(capture), 1);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
        Ok(())
    }

    fn texture(&self, texture: BackdropTexture) -> Result<&ProtocolObject<dyn MTLTexture>> {
        self.scratch[texture.index()]
            .as_deref()
            .context("retrieving a prepared backdrop texture")
    }
}

/// A sample on its way from the GPU to the surface that asked for it. Dropping
/// it tells the surface that there will be none.
pub(crate) struct SampleReadback {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    sample: BackdropSample,
}

impl SampleReadback {
    /// Delivers the sample.
    ///
    /// # Safety
    /// The command buffer that writes the sample must have completed.
    pub unsafe fn finish(self) {
        // SAFETY: The buffer is shared with the CPU, has this length, and the
        // caller guarantees that the GPU is done with it.
        let rgba =
            unsafe { slice::from_raw_parts(self.buffer.contents().cast().as_ptr(), SAMPLE_BYTES) };
        self.sample.finish(rgba);
    }
}

fn new_texture(
    device: &ProtocolObject<dyn MTLDevice>,
    [width, height]: [u32; 2],
    format: MTLPixelFormat,
) -> Result<Texture> {
    let descriptor = MTLTextureDescriptor::new();
    // SAFETY: The size is positive and does not exceed the frame's, apart from
    // rounding that stops at the device limit.
    unsafe {
        descriptor.setWidth(width as usize);
        descriptor.setHeight(height as usize);
    }
    descriptor.setPixelFormat(format);
    descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .with_context(|| format!("allocating a {width}x{height} backdrop texture"))
}

fn build_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    shader: BackdropShader,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let function = |name: &str| {
        library
            .newFunctionWithName(&NSString::from_str(name))
            .with_context(|| format!("locating backdrop function {name}"))
    };
    let vertex_function = function(BackdropShader::VERTEX_ENTRY_POINT)?;
    let fragment_function = function(shader.entry_point())?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(shader.entry_point())));
    descriptor.setVertexFunction(Some(vertex_function.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_function.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setPixelFormat(if shader == BackdropShader::Sample {
        MTLPixelFormat::RGBA8Unorm
    } else {
        MTLPixelFormat::BGRA8Unorm
    });
    if matches!(shader, BackdropShader::Filter | BackdropShader::Glass) {
        // Only these draw into the frame, next to its depth attachment.
        descriptor.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);
    }
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {} pipeline", shader.entry_point()))
}
