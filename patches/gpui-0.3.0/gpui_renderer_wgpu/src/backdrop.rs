//! Runs the passes of [`gpui::BackdropPlan`].

use gpui::{
    BACKDROP_SAMPLE_SIZE, BackdropFrame, BackdropPass, BackdropSample, BackdropShader,
    BackdropTexture, BackdropUniforms, scratch_texture_size,
};
use std::num::NonZeroU64;

/// Uniform blocks are bound one at a time, at the largest offset alignment any
/// device asks for.
const UNIFORM_STRIDE: u64 = 256;
const _: () = assert!(size_of::<BackdropUniforms>() as u64 == UNIFORM_STRIDE);

/// Sampled rows are padded to the alignment that texture copies need.
const SAMPLE_BYTES_PER_ROW: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

struct ScratchTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl ScratchTexture {
    fn new(
        device: &wgpu::Device,
        label: &str,
        [width, height]: [u32; 2],
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { texture, view }
    }

    fn size(&self) -> [u32; 2] {
        [self.texture.width(), self.texture.height()]
    }
}

/// Textures and buffers that only frames with a backdrop surface need.
struct FrameTextures {
    scratch: [Option<ScratchTexture>; BackdropTexture::COUNT],
    /// One for each texture a pass reads, along with the capture.
    bind_groups: [Option<wgpu::BindGroup>; BackdropTexture::COUNT],
    uniforms: Option<wgpu::Buffer>,
    /// The uniform block of each plan's composite. The ones of its other passes
    /// follow in order.
    first_uniforms: Vec<u32>,
    sample: Option<ScratchTexture>,
}

impl Default for FrameTextures {
    fn default() -> Self {
        Self {
            scratch: [const { None }; BackdropTexture::COUNT],
            bind_groups: [const { None }; BackdropTexture::COUNT],
            uniforms: None,
            first_uniforms: Vec::new(),
            sample: None,
        }
    }
}

/// A frame drawn aside because its real target cannot be read back.
struct SceneTexture {
    target: ScratchTexture,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub(crate) struct BackdropRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: [wgpu::RenderPipeline; BackdropShader::ALL.len()],
    textures: FrameTextures,
    scene_texture: Option<SceneTexture>,
}

impl BackdropRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(UNIFORM_STRIDE),
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop_shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("backdrop.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = BackdropShader::ALL.map(|shader| {
            // Only these draw into the frame, next to its depth attachment.
            let draws_into_frame = matches!(shader, BackdropShader::Filter | BackdropShader::Glass);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(shader.entry_point()),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(BackdropShader::VERTEX_ENTRY_POINT),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(shader.entry_point()),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: if shader == BackdropShader::Sample {
                            wgpu::TextureFormat::Rgba8Unorm
                        } else {
                            format
                        },
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: draws_into_frame.then(|| wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            format,
            layout,
            sampler,
            pipelines,
            textures: FrameTextures::default(),
            scene_texture: None,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Releases what a scene without backdrop surfaces has no use for.
    pub fn release_textures(&mut self) {
        self.textures = FrameTextures::default();
        self.scene_texture = None;
    }

    /// Uploads the uniforms and makes room for every pass of the frame.
    pub fn prepare(&mut self, frame: &BackdropFrame) {
        let Self {
            device,
            queue,
            textures,
            ..
        } = self;
        let mut rebind = false;
        let limit = device.limits().max_texture_dimension_2d;
        for (slot, needed) in textures.scratch.iter_mut().zip(frame.scratch_sizes()) {
            let current = slot.as_ref().map_or([0; 2], ScratchTexture::size);
            let Some(size) = scratch_texture_size(current, needed, limit) else {
                continue;
            };
            rebind = true;
            *slot = (size != [0; 2]).then(|| {
                ScratchTexture::new(
                    device,
                    "backdrop_scratch_texture",
                    size,
                    self.format,
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST,
                )
            });
        }

        textures.first_uniforms.clear();
        let mut blocks = Vec::<BackdropUniforms>::new();
        for plan in &frame.plans {
            textures.first_uniforms.push(blocks.len() as u32);
            blocks.push(plan.composite.uniforms);
            blocks.extend(plan.passes.iter().map(|(_, pass)| pass.uniforms));
            blocks.extend(plan.sample.iter().map(|(pass, _)| pass.uniforms));
        }
        let needed = blocks.len() as u64 * UNIFORM_STRIDE;
        if textures
            .uniforms
            .as_ref()
            .is_none_or(|buffer| buffer.size() < needed)
        {
            rebind = true;
            textures.uniforms = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("backdrop_uniforms"),
                size: needed.next_power_of_two(),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let uniforms = textures.uniforms.as_ref().expect("uniform buffer was created");
        queue.write_buffer(uniforms, 0, bytemuck::cast_slice(&blocks));

        if rebind {
            let capture = textures.scratch[BackdropTexture::CAPTURE.index()].as_ref();
            for (group, source) in textures.bind_groups.iter_mut().zip(&textures.scratch) {
                *group = source.as_ref().zip(capture).map(|(source, capture)| {
                    create_bind_group(
                        device,
                        &self.layout,
                        &self.sampler,
                        uniforms,
                        &source.view,
                        &capture.view,
                    )
                });
            }
        }
    }

    /// Copies the pixels below a surface out of `target` and filters them. The
    /// returned readback has to be started once the frame is submitted.
    pub fn encode_scratch_passes(
        &mut self,
        frame: &mut BackdropFrame,
        index: usize,
        target: &wgpu::Texture,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<SampleReadback> {
        let plan = &mut frame.plans[index];
        let capture = self.textures.scratch[BackdropTexture::CAPTURE.index()].as_ref()?;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: plan.capture.x,
                    y: plan.capture.y,
                    z: 0,
                },
                ..target.as_image_copy()
            },
            capture.texture.as_image_copy(),
            wgpu::Extent3d {
                width: plan.capture.width,
                height: plan.capture.height,
                depth_or_array_layers: 1,
            },
        );

        let mut uniform = self.textures.first_uniforms[index];
        for (target, pass) in &plan.passes {
            uniform += 1;
            if let Some(target) = &self.textures.scratch[target.index()] {
                self.encode_pass(encoder, &target.view, pass, uniform);
            }
        }

        let (pass, sample) = plan.sample.take()?;
        if self.textures.sample.is_none() {
            self.textures.sample = Some(ScratchTexture::new(
                &self.device,
                "backdrop_sample_texture",
                [BACKDROP_SAMPLE_SIZE; 2],
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            ));
        }
        let texture = self.textures.sample.as_ref()?;
        self.encode_pass(encoder, &texture.view, &pass, uniform + 1);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop_sample_readback"),
            size: u64::from(SAMPLE_BYTES_PER_ROW * BACKDROP_SAMPLE_SIZE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SAMPLE_BYTES_PER_ROW),
                    rows_per_image: None,
                },
            },
            texture.texture.size(),
        );
        Some(SampleReadback { buffer, sample })
    }

    fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        pass: &BackdropPass,
        uniform: u32,
    ) {
        let mut render_pass = begin_color_pass(encoder, "backdrop_pass", target);
        render_pass.set_viewport(
            0.0,
            0.0,
            pass.size[0] as f32,
            pass.size[1] as f32,
            0.0,
            1.0,
        );
        self.draw(&mut render_pass, pass, uniform);
    }

    /// Draws a surface into the frame, after its scratch passes.
    pub fn draw_composite(
        &self,
        frame: &BackdropFrame,
        index: usize,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        let uniform = self.textures.first_uniforms[index];
        self.draw(pass, &frame.plans[index].composite, uniform);
    }

    fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>, pass: &BackdropPass, uniform: u32) {
        let Some(bind_group) = &self.textures.bind_groups[pass.source.index()] else {
            return;
        };
        render_pass.set_pipeline(&self.pipelines[pass.shader.index()]);
        render_pass.set_bind_group(0, bind_group, &[uniform * UNIFORM_STRIDE as u32]);
        render_pass.draw(0..4, 0..1);
    }

    /// Returns a texture to draw the scene into when the frame's own target
    /// does not allow copies. Finish with [`Self::present_scene_texture`].
    pub fn scene_texture(&mut self, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
        if let Some(scene) = &self.scene_texture
            && scene.target.size() == size
        {
            return (scene.target.texture.clone(), scene.target.view.clone());
        }
        let target = ScratchTexture::new(
            &self.device,
            "backdrop_scene_texture",
            size,
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop_scene_uniforms"),
            size: UNIFORM_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(
            &uniforms,
            0,
            bytemuck::bytes_of(&BackdropPass::copy(size).uniforms),
        );
        let bind_group = create_bind_group(
            &self.device,
            &self.layout,
            &self.sampler,
            &uniforms,
            &target.view,
            &target.view,
        );
        let result = (target.texture.clone(), target.view.clone());
        self.scene_texture = Some(SceneTexture {
            target,
            uniforms,
            bind_group,
        });
        result
    }

    /// Copies the finished scene into the frame's real target.
    pub fn present_scene_texture(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) {
        let Some(scene) = &self.scene_texture else {
            return;
        };
        debug_assert_eq!(scene.uniforms.size(), UNIFORM_STRIDE);
        let mut pass = begin_color_pass(encoder, "backdrop_present_pass", target);
        pass.set_pipeline(&self.pipelines[BackdropShader::Blur.index()]);
        pass.set_bind_group(0, &scene.bind_group, &[0]);
        pass.draw(0..4, 0..1);
    }
}

fn begin_color_pass<'encoder>(
    encoder: &'encoder mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
) -> wgpu::RenderPass<'encoder> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        ..Default::default()
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    uniforms: &wgpu::Buffer,
    source: &wgpu::TextureView,
    capture: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("backdrop_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniforms,
                    offset: 0,
                    size: NonZeroU64::new(UNIFORM_STRIDE),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(capture),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// A sample on its way from the GPU to the surface that asked for it.
pub(crate) struct SampleReadback {
    buffer: wgpu::Buffer,
    sample: BackdropSample,
}

impl SampleReadback {
    /// Delivers the sample once the submission that produced it is done. A
    /// failure drops it, which the surface is told about.
    pub fn start(self) {
        let Self { buffer, sample } = self;
        let mapped = buffer.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if result.is_err() {
                    return;
                }
                let Ok(rows) = mapped.slice(..).get_mapped_range() else {
                    return;
                };
                let row_length = BACKDROP_SAMPLE_SIZE as usize * 4;
                let rgba = rows
                    .chunks(SAMPLE_BYTES_PER_ROW as usize)
                    .flat_map(|row| &row[..row_length])
                    .copied()
                    .collect::<Vec<_>>();
                sample.finish(&rgba);
            });
    }
}
