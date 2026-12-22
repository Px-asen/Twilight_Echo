//! Surfaces computed from the pixels already painted below them.
//!
//! The scene only records what an effect looks like. [`PaintSurface::backdrop_plan`]
//! turns it into texture copies and shader passes, so every renderer runs the
//! same passes with the same numbers and only supplies the GPU calls.

use crate::{Bounds, PaintSurface, PaintSurfaceSource, PrimitiveBatch, ScaledPixels, Scene};
use smallvec::SmallVec;
use std::{fmt::Debug, ops::Range, sync::Arc};

/// An effect applied to the pixels below a surface.
#[derive(Clone, Debug)]
pub struct PaintBackdrop {
    /// What to compute from the backdrop.
    pub effect: BackdropEffect,
    /// Blends the effect over the untouched backdrop, in `[0, 1]`.
    pub opacity: f32,
}

/// The kinds of effect a renderer can apply to a backdrop.
#[derive(Clone, Debug)]
pub enum BackdropEffect {
    /// A CSS-style `backdrop-filter`.
    Filter(BackdropFilter),
    /// A refracting glass panel.
    Glass(BackdropGlass),
    /// A glass panel that picks one of two materials from the pixels below it.
    AdaptiveGlass {
        /// The materials [`BackdropObserver::material`] selects from.
        materials: [BackdropGlass; 2],
        /// Watches the backdrop and chooses the material.
        observer: Arc<dyn BackdropObserver>,
    },
}

/// A Gaussian blur followed by a saturation change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropFilter {
    /// The blur's standard deviation in device pixels.
    pub sigma: f32,
    /// The CSS `saturate()` amount, where `1` changes nothing.
    pub saturation: f32,
    /// Extends the surface's own edge pixels instead of blurring its
    /// neighbours into it.
    pub clamp_to_bounds: bool,
}

/// The optics of a glass panel, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropGlass {
    /// How strongly the backdrop is diffused.
    pub blur: f32,
    /// How much of the diffused backdrop replaces the sharp one, in `[0, 1]`.
    pub blur_weight: f32,
    /// How far the rim bends red, green and blue inwards.
    pub refraction: [f32; 3],
    /// Moves everything seen through the panel.
    pub shift: [f32; 2],
    /// The direction the light comes from, in radians, with zero at the bottom
    /// and a positive angle turning towards the left.
    pub light_angle: f32,
    /// The saturation of the transmitted light, where `1` changes nothing.
    pub saturation: f32,
    /// The contrast of the transmitted light, where `1` changes nothing.
    pub contrast: f32,
    /// The brightness of the transmitted light, where `1` changes nothing.
    pub brightness: f32,
    /// The strength of the highlight along the rim.
    pub specular: f32,
    /// The color mixed into the transmitted light. Alpha is the amount.
    pub tint: [f32; 4],
}

impl BackdropEffect {
    /// Scales the effect with the surface it belongs to. Glass diffusion is a
    /// property of the material, so it stays as it is.
    pub(crate) fn scale(&mut self, scale: f32) {
        let scale_glass = |glass: &mut BackdropGlass| {
            glass.refraction = glass.refraction.map(|value| value * scale);
            glass.shift = glass.shift.map(|value| value * scale);
        };
        match self {
            Self::Filter(filter) => filter.sigma *= scale,
            Self::Glass(glass) => scale_glass(glass),
            Self::AdaptiveGlass { materials, .. } => materials.iter_mut().for_each(scale_glass),
        }
    }

    /// The observer of an adaptive effect.
    pub fn observer(&self) -> Option<&Arc<dyn BackdropObserver>> {
        match self {
            Self::AdaptiveGlass { observer, .. } => Some(observer),
            Self::Filter(_) | Self::Glass(_) => None,
        }
    }
}

/// Chooses the material of a [`BackdropEffect::AdaptiveGlass`].
///
/// Renderers call this while drawing, so an existing scene adapts to what is
/// below it without being painted again.
pub trait BackdropObserver: Send + Sync + Debug {
    /// The index of the material to draw with.
    fn material(&self) -> usize;

    /// Called for every frame that draws the surface. Returning `true` asks for
    /// one sample, which is answered with [`Self::finish_sample`].
    fn begin_sample(&self) -> bool;

    /// Receives [`BACKDROP_SAMPLE_SIZE`]² RGBA8 texels of the backdrop, or
    /// `None` when the renderer could not read them.
    fn finish_sample(&self, rgba: Option<&[u8]>);

    /// Whether a requested sample has not arrived yet, or changed the material
    /// since it was last drawn. The window presents the scene again until then.
    fn needs_present(&self) -> bool;
}

/// A sample requested by a [`BackdropObserver`]. Dropping it without an answer
/// reports the failure, so an observer never waits for a lost frame.
#[derive(Debug)]
pub struct BackdropSample(Option<Arc<dyn BackdropObserver>>);

impl BackdropSample {
    /// Hands the sampled RGBA8 texels to the observer.
    pub fn finish(mut self, rgba: &[u8]) {
        if let Some(observer) = self.0.take() {
            observer.finish_sample(Some(rgba));
        }
    }
}

impl Drop for BackdropSample {
    fn drop(&mut self) {
        if let Some(observer) = self.0.take() {
            observer.finish_sample(None);
        }
    }
}

/// The width and height of the texture a [`BackdropSample`] is read from.
pub const BACKDROP_SAMPLE_SIZE: u32 = 8;

/// The uniform block shared by all backdrop shaders. See `backdrop.wgsl` for
/// the meaning of each register.
pub type BackdropUniforms = [[f32; 4]; 16];

/// A rectangle of whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackdropRegion {
    /// The leftmost pixel.
    pub x: u32,
    /// The topmost pixel.
    pub y: u32,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
}

/// A scratch texture used while drawing one surface.
///
/// Each reduction level has two textures so a pass never reads what it writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BackdropTexture(u8);

impl BackdropTexture {
    /// The most times a backdrop is halved.
    const MAX_LEVEL: usize = 7;
    /// How many distinct scratch textures exist.
    pub const COUNT: usize = 2 * (Self::MAX_LEVEL + 1);
    /// The full-resolution copy of the pixels below the surface.
    pub const CAPTURE: Self = Self(0);

    const fn primary(level: usize) -> Self {
        Self(2 * level as u8)
    }

    const fn secondary(level: usize) -> Self {
        Self(2 * level as u8 + 1)
    }

    /// The texture's position in a list of [`Self::COUNT`] textures.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// The fragment shaders of `backdrop.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackdropShader {
    /// One axis of a Gaussian blur, or a plain reduction by two.
    Blur,
    /// A diffusing reduction by two.
    KawaseDown,
    /// A diffusing enlargement by two.
    KawaseUp,
    /// The backdrop sample for a [`BackdropObserver`].
    Sample,
    /// Draws a [`BackdropFilter`] into the frame.
    Filter,
    /// Draws a [`BackdropGlass`] into the frame.
    Glass,
}

impl BackdropShader {
    /// Every shader, in the order of [`Self::index`].
    pub const ALL: [Self; 6] = [
        Self::Blur,
        Self::KawaseDown,
        Self::KawaseUp,
        Self::Sample,
        Self::Filter,
        Self::Glass,
    ];

    /// The vertex function shared by all of them.
    pub const VERTEX_ENTRY_POINT: &'static str = "vs_backdrop";

    /// The shader's position in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The name of the fragment function.
    pub fn entry_point(self) -> &'static str {
        match self {
            Self::Blur => "fs_backdrop_blur",
            Self::KawaseDown => "fs_backdrop_kawase_down",
            Self::KawaseUp => "fs_backdrop_kawase_up",
            Self::Sample => "fs_backdrop_sample",
            Self::Filter => "fs_backdrop_filter",
            Self::Glass => "fs_backdrop_glass",
        }
    }
}

/// One four-vertex triangle strip.
#[derive(Clone, Copy, Debug)]
pub struct BackdropPass {
    /// The fragment shader to run.
    pub shader: BackdropShader,
    /// The first texture it reads. The second one is always the capture.
    pub source: BackdropTexture,
    /// The size of the viewport, which starts at the target's top left corner.
    pub size: [u32; 2],
    /// The values it runs with.
    pub uniforms: BackdropUniforms,
}

/// Everything needed to draw a backdrop surface.
#[derive(Debug)]
pub struct BackdropPlan {
    /// The part of the frame to copy to the origin of [`BackdropTexture::CAPTURE`].
    pub capture: BackdropRegion,
    /// Passes from one scratch texture into another, in order.
    pub passes: SmallVec<[(BackdropTexture, BackdropPass); 8]>,
    /// A pass into a [`BACKDROP_SAMPLE_SIZE`]² RGBA8 texture to read back.
    pub sample: Option<(BackdropPass, BackdropSample)>,
    /// The pass that replaces the surface's pixels in the frame, without blending.
    pub composite: BackdropPass,
}

/// How to draw a scene, given that some surfaces read the frame below them.
#[derive(Debug)]
pub struct BackdropFrame {
    /// The backdrop surfaces that change the frame, in drawing order.
    pub plans: Vec<BackdropPlan>,
    /// The render passes that draw the scene. There is always at least one.
    pub segments: Vec<SceneSegment>,
}

/// The part of a scene drawn in one render pass.
///
/// Renderers draw the opaque quads of a pass ahead of everything else in it, so
/// each surface that reads the frame starts a new pass, with a cleared depth
/// buffer. Otherwise it would see quads that belong above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneSegment {
    /// The index in [`BackdropFrame::plans`] of the surface to draw first. Its
    /// other passes run before this one begins.
    pub backdrop: Option<usize>,
    /// The quads that belong to the segment's batches.
    pub quads: Range<usize>,
    /// How many of the scene's next batches to draw.
    pub batch_count: usize,
}

impl BackdropFrame {
    /// Plans every backdrop surface of a scene drawn into a `viewport`-sized
    /// frame. Call this once per drawn frame, because it also takes the
    /// observers' requests for samples.
    pub fn new(scene: &Scene, viewport: [u32; 2]) -> Self {
        let mut frame = Self::without_backdrops(scene);
        if !scene.surfaces.iter().any(PaintSurface::reads_backdrop) {
            return frame;
        }
        frame.segments.clear();
        let mut segment = SceneSegment {
            backdrop: None,
            quads: 0..0,
            batch_count: 0,
        };
        for batch in scene.batches() {
            segment.batch_count += 1;
            match batch {
                PrimitiveBatch::Quads(range) => segment.quads.end = range.end,
                PrimitiveBatch::Surfaces(range) => {
                    for surface in &scene.surfaces[range] {
                        let Some(plan) = surface.backdrop_plan(viewport) else {
                            continue;
                        };
                        let next = SceneSegment {
                            backdrop: Some(frame.plans.len()),
                            quads: segment.quads.end..segment.quads.end,
                            batch_count: 0,
                        };
                        frame.plans.push(plan);
                        frame.segments.push(std::mem::replace(&mut segment, next));
                    }
                }
                _ => {}
            }
        }
        frame.segments.push(segment);
        frame
    }

    /// Draws the scene in one pass, leaving out its backdrop surfaces.
    pub fn without_backdrops(scene: &Scene) -> Self {
        Self {
            plans: Vec::new(),
            segments: vec![SceneSegment {
                backdrop: None,
                quads: 0..scene.quads.len(),
                batch_count: usize::MAX,
            }],
        }
    }

    /// The size each scratch texture needs to serve all plans in turn, by
    /// [`BackdropTexture::index`]. It is zero for unused ones.
    pub fn scratch_sizes(&self) -> [[u32; 2]; BackdropTexture::COUNT] {
        let mut sizes = [[0; 2]; BackdropTexture::COUNT];
        for plan in &self.plans {
            let capture = (BackdropTexture::CAPTURE, plan.capture.level_size(0));
            let targets = plan.passes.iter().map(|(target, pass)| (*target, pass.size));
            for (texture, [width, height]) in targets.chain([capture]) {
                let size = &mut sizes[texture.index()];
                *size = [size[0].max(width), size[1].max(height)];
            }
        }
        sizes
    }
}

/// Chooses the size of a scratch texture that has to hold `needed` texels.
/// Returns `None` when a texture of the `current` size still serves.
///
/// Moving surfaces change their size by a few pixels from frame to frame. This
/// leaves room for that, without holding on to a texture that has become far
/// too big.
pub fn scratch_texture_size(current: [u32; 2], needed: [u32; 2], limit: u32) -> Option<[u32; 2]> {
    let area = |[width, height]: [u32; 2]| u64::from(width) * u64::from(height);
    let rounded = needed.map(|length| length.next_multiple_of(64).min(limit));
    let fits = needed[0] <= current[0] && needed[1] <= current[1];
    (!fits || area(current) > 4 * area(rounded)).then_some(rounded)
}

/// Six bilinear pairs on either side cover every texel out to three sigma.
const MAX_SIGMA: f32 = 4.;

impl PaintSurface {
    /// Whether the pixels painted before the surface have to be complete
    /// before it is drawn.
    pub fn reads_backdrop(&self) -> bool {
        matches!(self.source, PaintSurfaceSource::Backdrop(_))
    }

    /// Plans the passes that draw a backdrop surface into a `viewport`-sized
    /// frame. Returns `None` when it would not change any pixel.
    ///
    /// Call this once per drawn frame, because it also takes the observer's
    /// request for a sample.
    pub fn backdrop_plan(&self, viewport: [u32; 2]) -> Option<BackdropPlan> {
        #[cfg_attr(
            not(any(target_os = "macos", target_os = "ios")),
            allow(irrefutable_let_patterns)
        )]
        let PaintSurfaceSource::Backdrop(PaintBackdrop { effect, opacity }) = &self.source else {
            return None;
        };
        let output = visible_pixels(self.bounds, self.content_mask.bounds, viewport);
        if output.width == 0 || output.height == 0 || !(*opacity > 0.) {
            return None;
        }
        let plan = Planner {
            surface: self,
            viewport,
            output,
            opacity: opacity.min(1.),
        };
        match effect {
            BackdropEffect::Filter(filter) => plan.filter(*filter),
            BackdropEffect::Glass(glass) => Some(plan.glass(glass, None)),
            BackdropEffect::AdaptiveGlass {
                materials,
                observer,
            } => {
                let sample = observer
                    .begin_sample()
                    .then(|| BackdropSample(Some(observer.clone())));
                let material = &materials[observer.material().min(materials.len() - 1)];
                Some(plan.glass(material, sample))
            }
        }
    }
}

/// The pixels a surface touches: partly covered ones belong to it, while the
/// clip is rounded the way a scissor rectangle is.
fn visible_pixels(
    bounds: Bounds<ScaledPixels>,
    clip: Bounds<ScaledPixels>,
    viewport: [u32; 2],
) -> BackdropRegion {
    let span = |start: f32, end: f32, clip_start: f32, clip_end: f32, limit: u32| {
        let start = start.floor().max(clip_start.round()).max(0.) as u32;
        let end = end.ceil().min(clip_end.round()).max(0.) as u32;
        (start, end.min(limit).saturating_sub(start))
    };
    let (x, width) = span(
        bounds.left().0,
        bounds.right().0,
        clip.left().0,
        clip.right().0,
        viewport[0],
    );
    let (y, height) = span(
        bounds.top().0,
        bounds.bottom().0,
        clip.top().0,
        clip.bottom().0,
        viewport[1],
    );
    BackdropRegion {
        x,
        y,
        width,
        height,
    }
}

impl BackdropRegion {
    /// Grows the region by `margin` and then to multiples of `alignment`, so
    /// that reductions average the same blocks of pixels wherever it moves.
    fn expanded(self, margin: u32, alignment: u32, viewport: [u32; 2]) -> Self {
        let span = |start: u32, length: u32, limit: u32| {
            let first = start.saturating_sub(margin) / alignment * alignment;
            let last = (start + length + margin)
                .next_multiple_of(alignment)
                .min(limit);
            (first, last - first)
        };
        let (x, width) = span(self.x, self.width, viewport[0]);
        let (y, height) = span(self.y, self.height, viewport[1]);
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The size left after halving the region `level` times.
    fn level_size(self, level: usize) -> [u32; 2] {
        [self.width, self.height].map(|length| length.div_ceil(1 << level))
    }
}

/// The centres of the outermost texels, which a bilinear read must not leave.
fn texel_limits([width, height]: [u32; 2]) -> [f32; 4] {
    [0.5, 0.5, width as f32 - 0.5, height as f32 - 0.5]
}

struct Planner<'a> {
    surface: &'a PaintSurface,
    viewport: [u32; 2],
    output: BackdropRegion,
    opacity: f32,
}

/// Named access to the registers of [`BackdropUniforms`].
#[derive(Clone, Copy, Default)]
struct Uniforms {
    output_rect: [f32; 4],
    output_size: [f32; 2],
    source_scale: f32,
    opacity: f32,
    source_origin: [f32; 2],
    capture_origin: [f32; 2],
    source_limits: [f32; 4],
    capture_limits: [f32; 4],
    surface: [f32; 4],
    corners: [f32; 4],
    axis: [f32; 2],
    center_weight: f32,
    saturation: f32,
    pairs: [[f32; 2]; 6],
    refraction: [f32; 3],
    lens_radius: f32,
    shift: [f32; 2],
    light: [f32; 2],
    contrast: f32,
    brightness: f32,
    specular: f32,
    blur_weight: f32,
    tint: [f32; 4],
    spread: f32,
}

impl Uniforms {
    /// A pass that fills a scratch texture from one with `source_size` texels.
    fn between(size: [u32; 2], source_size: [u32; 2], source_scale: f32) -> Self {
        let output_size = size.map(|length| length as f32);
        Self {
            output_rect: [0., 0., output_size[0], output_size[1]],
            output_size,
            source_scale,
            source_limits: texel_limits(source_size),
            center_weight: 1.,
            saturation: 1.,
            opacity: 1.,
            ..Self::default()
        }
    }

    /// One linear sample at the weighted centroid combines two neighbouring
    /// texels exactly, leaving no gaps between taps at large radii.
    fn set_gaussian(&mut self, sigma: f32) {
        let weight = |distance: f32| (-0.5 * (distance / sigma).powi(2)).exp();
        let mut sum = 1.;
        for (index, pair) in self.pairs.iter_mut().enumerate() {
            let near = (2 * index + 1) as f32;
            let far_weight = weight(near + 1.);
            let total = weight(near) + far_weight;
            *pair = [near + far_weight / total.max(f32::MIN_POSITIVE), total];
            sum += 2. * total;
        }
        self.center_weight = 1. / sum;
        for pair in &mut self.pairs {
            pair[1] /= sum;
        }
    }

    fn registers(self) -> BackdropUniforms {
        let join = |a: [f32; 2], b: [f32; 2]| [a[0], a[1], b[0], b[1]];
        let [red, green, blue] = self.refraction;
        [
            self.output_rect,
            join(self.output_size, [self.source_scale, self.opacity]),
            join(self.source_origin, self.capture_origin),
            self.source_limits,
            self.capture_limits,
            self.surface,
            self.corners,
            join(self.axis, [self.center_weight, self.saturation]),
            join(self.pairs[0], self.pairs[1]),
            join(self.pairs[2], self.pairs[3]),
            join(self.pairs[4], self.pairs[5]),
            [red, green, blue, self.lens_radius],
            join(self.shift, self.light),
            [
                self.contrast,
                self.brightness,
                self.specular,
                self.blur_weight,
            ],
            self.tint,
            [self.spread, 0., 0., 0.],
        ]
    }
}

impl Planner<'_> {
    /// The final pass over the visible pixels, reading a source whose texels
    /// each cover `1 / source_scale` pixels of the capture.
    fn composite(&self, capture: BackdropRegion, source_size: [u32; 2], source_scale: f32) -> Uniforms {
        let bounds = self.surface.bounds;
        let half_side = 0.5 * bounds.size.width.0.min(bounds.size.height.0).max(0.);
        let corners = self
            .surface
            .corner_radii
            .map(|radius| radius.0.clamp(0., half_side));
        let origin = [capture.x as f32, capture.y as f32];
        Uniforms {
            output_rect: [
                self.output.x as f32,
                self.output.y as f32,
                self.output.width as f32,
                self.output.height as f32,
            ],
            opacity: self.opacity,
            source_origin: origin,
            capture_origin: origin,
            capture_limits: texel_limits([capture.width, capture.height]),
            surface: [
                bounds.left().0,
                bounds.top().0,
                bounds.size.width.0,
                bounds.size.height.0,
            ],
            corners: [
                corners.top_left,
                corners.top_right,
                corners.bottom_right,
                corners.bottom_left,
            ],
            ..Uniforms::between(self.viewport, source_size, source_scale)
        }
    }

    fn filter(self, filter: BackdropFilter) -> Option<BackdropPlan> {
        let max_level = BackdropTexture::MAX_LEVEL;
        let sigma = filter.sigma.clamp(0., MAX_SIGMA * (1 << max_level) as f32);
        if sigma == 0. && filter.saturation == 1. {
            return None;
        }
        let levels = (0..max_level)
            .find(|level| sigma <= MAX_SIGMA * (1 << level) as f32)
            .unwrap_or(max_level);
        let alignment = 1 << levels;
        // Three sigma of blur, and the block a reduced texel stands for.
        let margin = if sigma > 0. {
            (3. * sigma).ceil() as u32 + 2 * alignment
        } else {
            0
        };
        let capture = self.output.expanded(margin, alignment, self.viewport);
        let capture_size = capture.level_size(0);

        // Neighbours have to be kept out of the first read, before a reduction
        // can mix them into an isolated element.
        let first_limits = if filter.clamp_to_bounds {
            let bounds = self.surface.bounds;
            let span = |start: f32, end: f32, origin: u32, length: u32| {
                let last = length as f32 - 0.5;
                let near = (start.ceil() + 0.5 - origin as f32).clamp(0.5, last);
                let far = (end.floor() - 0.5 - origin as f32).clamp(near, last);
                [near, far]
            };
            let [left, right] = span(bounds.left().0, bounds.right().0, capture.x, capture.width);
            let [top, bottom] = span(bounds.top().0, bounds.bottom().0, capture.y, capture.height);
            [left, top, right, bottom]
        } else {
            texel_limits(capture_size)
        };

        let mut passes = SmallVec::new();
        let mut source = BackdropTexture::CAPTURE;
        let mut source_size = capture_size;
        let mut source_limits = first_limits;
        for level in 1..=levels {
            let size = capture.level_size(level);
            let target = BackdropTexture::primary(level);
            let uniforms = Uniforms {
                source_limits,
                ..Uniforms::between(size, source_size, 2.)
            };
            passes.push((target, BackdropPass::new(BackdropShader::Blur, source, size, uniforms)));
            (source, source_size, source_limits) = (target, size, texel_limits(size));
        }

        let scale = alignment as f32;
        let mut composite = self.composite(capture, source_size, 1. / scale);
        composite.saturation = filter.saturation;
        composite.source_limits = source_limits;
        if sigma > 0. {
            // Take out the variance the box reduction and the bilinear
            // enlargement add on their own.
            let remaining = (sigma * sigma - (scale * scale - 1.) * 0.25).sqrt() / scale;
            let mut blur = Uniforms {
                source_limits,
                axis: [1., 0.],
                ..Uniforms::between(source_size, source_size, 1.)
            };
            blur.set_gaussian(remaining);
            let horizontal = BackdropTexture::secondary(levels);
            passes.push((
                horizontal,
                BackdropPass::new(BackdropShader::Blur, source, source_size, blur),
            ));
            blur.axis = [0., 1.];
            blur.source_limits = texel_limits(source_size);
            composite.source_limits = blur.source_limits;
            if levels == 0 {
                // The composite runs at the same resolution, so it can finish
                // the blur itself.
                composite.axis = blur.axis;
                composite.center_weight = blur.center_weight;
                composite.pairs = blur.pairs;
                source = horizontal;
            } else {
                passes.push((
                    source,
                    BackdropPass::new(BackdropShader::Blur, horizontal, source_size, blur),
                ));
            }
        }
        Some(BackdropPlan {
            capture,
            passes,
            sample: None,
            composite: BackdropPass::new(BackdropShader::Filter, source, self.viewport, composite),
        })
    }

    fn glass(self, glass: &BackdropGlass, sample: Option<BackdropSample>) -> BackdropPlan {
        let levels = match glass.blur {
            blur if !(blur > 0.05) => 0,
            blur if blur <= 4. => 1,
            blur if blur <= 11. => 2,
            blur if blur <= 23. => 3,
            _ => 4,
        };
        let spread = (glass.blur / 5.).clamp(0.4, 2.8);
        let down_spread = |level: usize| spread * (1. + level as f32 * 0.25);

        // How far the diffusion reaches, plus how far the lens looks aside.
        let mut reach = glass.refraction.iter().copied().fold(0., f32::max)
            + glass.shift.iter().copied().map(f32::abs).fold(0., f32::max);
        for level in 0..levels {
            let texel = (1 << level) as f32;
            reach += (down_spread(level) + 1.) * texel;
            if level > 0 {
                reach += (2. * spread + 1.) * 2. * texel;
            }
        }
        let alignment = 1 << levels;
        let capture = self
            .output
            .expanded(reach.ceil() as u32 + 1, alignment, self.viewport);

        let mut passes = SmallVec::new();
        let mut source = BackdropTexture::CAPTURE;
        for level in 0..levels {
            let size = capture.level_size(level + 1);
            let target = BackdropTexture::primary(level + 1);
            let uniforms = Uniforms {
                spread: down_spread(level),
                ..Uniforms::between(size, capture.level_size(level), 2.)
            };
            passes.push((
                target,
                BackdropPass::new(BackdropShader::KawaseDown, source, size, uniforms),
            ));
            source = target;
        }
        for level in (1..levels).rev() {
            let size = capture.level_size(level);
            let target = BackdropTexture::secondary(level);
            let uniforms = Uniforms {
                spread,
                ..Uniforms::between(size, capture.level_size(level + 1), 0.5)
            };
            passes.push((
                target,
                BackdropPass::new(BackdropShader::KawaseUp, source, size, uniforms),
            ));
            source = target;
        }

        let (source_level, source_scale) = if levels == 0 { (0, 1.) } else { (1, 0.5) };
        let mut composite =
            self.composite(capture, capture.level_size(source_level), source_scale);
        // Corners may differ, while one lens has to stay continuous across the
        // panel's centre lines, so it bends light by their average radius.
        composite.lens_radius = composite.corners.iter().sum::<f32>() * 0.25;
        composite.refraction = glass.refraction;
        composite.shift = glass.shift;
        composite.light = [-glass.light_angle.sin(), glass.light_angle.cos()];
        composite.saturation = glass.saturation;
        composite.contrast = glass.contrast;
        composite.brightness = glass.brightness;
        composite.specular = glass.specular;
        composite.tint = glass.tint;
        composite.blur_weight = if levels == 0 { 0. } else { glass.blur_weight };

        let sample = sample.map(|sample| {
            let size = [BACKDROP_SAMPLE_SIZE; 2];
            let uniforms = Uniforms {
                surface: [
                    (self.output.x - capture.x) as f32,
                    (self.output.y - capture.y) as f32,
                    self.output.width as f32,
                    self.output.height as f32,
                ],
                ..Uniforms::between(size, capture.level_size(0), 1.)
            };
            let pass =
                BackdropPass::new(BackdropShader::Sample, BackdropTexture::CAPTURE, size, uniforms);
            (pass, sample)
        });
        BackdropPlan {
            capture,
            passes,
            sample,
            composite: BackdropPass::new(BackdropShader::Glass, source, self.viewport, composite),
        }
    }
}

impl BackdropPass {
    /// Copies a whole texture into a target of the same size.
    pub fn copy(size: [u32; 2]) -> Self {
        Self::new(
            BackdropShader::Blur,
            BackdropTexture::CAPTURE,
            size,
            Uniforms::between(size, size, 1.),
        )
    }

    fn new(
        shader: BackdropShader,
        source: BackdropTexture,
        size: [u32; 2],
        uniforms: Uniforms,
    ) -> Self {
        Self {
            shader,
            source,
            size,
            uniforms: uniforms.registers(),
        }
    }
}
