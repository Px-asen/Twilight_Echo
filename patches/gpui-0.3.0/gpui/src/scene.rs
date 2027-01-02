// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, HitboxId, Hsla,
    NativeViewId, Path, PathTiles, Pixels, Point, Radians, ScaledPixels, Size, TimedTransformation,
    bounds_tree::BoundsTree,
};
use smallvec::SmallVec;
use std::{
    collections::VecDeque, ffi::c_void, fmt::Debug, iter::Peekable, ops::Range, rc::Rc, slice,
    sync::Arc, time::Duration,
};

#[expect(missing_docs)]
pub type DrawOrder = u32;

/// A boolean stored as a `u32` so that GPU-facing structs contain no
/// compiler-inserted padding bytes, which would be undefined behavior to
/// reinterpret as `&[u8]` when writing instance buffers. Guaranteed to be
/// `0` or `1` by construction; shaders read it as a `u32`/`uint`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct PaddedBool32(u32);

impl From<bool> for PaddedBool32 {
    fn from(value: bool) -> Self {
        PaddedBool32(value as u32)
    }
}

impl PaddedBool32 {
    /// The wrapped boolean.
    pub fn as_bool(self) -> bool {
        self.0 != 0
    }
}

struct Layer {
    primitives: SmallVec<[Range<usize>; 1]>,
    bounds: Bounds<ScaledPixels>,
    max_kind: PrimitiveKind,
    max_shared_kind: PrimitiveKind,
    /// Whether a native view was painted in the layer, which then can't be
    /// drawn as one: what was painted after the view has to cover it.
    has_native_view: bool,
    transforms: SmallVec<[PaintTransform; 2]>,
}

/// A uniform paint transform. Layout and event coordinates are unchanged.
#[derive(Clone, Copy, Debug)]
pub struct PaintTransform {
    /// Positive uniform scale.
    pub scale: f32,
    /// Translation in device pixels, applied after scaling.
    pub translation: Point<ScaledPixels>,
    /// The ancestor clip, which stays outside the transformed subtree.
    pub clip: ContentMask<ScaledPixels>,
}
impl PaintTransform {
    fn bounds(self, b: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        Bounds::new(b.origin * self.scale + self.translation, b.size.map(|v| v * self.scale))
    }
    fn mask(self, mask: ContentMask<ScaledPixels>) -> ContentMask<ScaledPixels> {
        let b = mask.bounds;
        let t = self.bounds(b);
        let outer = self.clip.bounds;
        // A child's own clipping edges move; inherited ancestor edges do not.
        ContentMask { bounds: Bounds::from_corners(
            Point::new(if b.left() <= outer.left() { outer.left() } else { t.left().max(outer.left()) },
                       if b.top() <= outer.top() { outer.top() } else { t.top().max(outer.top()) }),
            Point::new(if b.right() >= outer.right() { outer.right() } else { t.right().min(outer.right()) },
                       if b.bottom() >= outer.bottom() { outer.bottom() } else { t.bottom().min(outer.bottom()) }),
        ) }
    }
    fn ramp(self, ramp: &mut [f32; 4]) {
        if ramp[1] != 0. { ramp[0] = ramp[0] * self.scale + self.translation.x.0; ramp[1] /= self.scale; }
    }
    fn primitive(self, mut p: Primitive) -> Primitive {
        let s = self.scale;
        let matrix = TransformationMatrix { rotation_scale: [[s, 0.], [0., s]], translation: [self.translation.x.0, self.translation.y.0] };
        match &mut p {
            Primitive::Quad(q) => {
                q.bounds = self.bounds(q.bounds); q.content_mask = self.mask(q.content_mask);
                q.corner_radii = q.corner_radii.map(|v| *v * s); q.border_widths = q.border_widths.map(|v| *v * s);
            }
            Primitive::Shadow(q) => {
                q.bounds = self.bounds(q.bounds); q.shape_bounds = self.bounds(q.shape_bounds); q.cutout_bounds = self.bounds(q.cutout_bounds);
                q.content_mask = self.mask(q.content_mask); q.blur_radius *= s;
                q.corner_radii = q.corner_radii.map(|v| *v * s); q.shape_corner_radii = q.shape_corner_radii.map(|v| *v * s);
            }
            Primitive::Underline(q) => { q.bounds = self.bounds(q.bounds); q.content_mask = self.mask(q.content_mask); q.thickness *= s; }
            Primitive::MonochromeSprite(q) => { q.transformation = matrix.compose(q.transformation); q.content_mask = self.mask(q.content_mask); self.ramp(&mut q.opacity_ramp); }
            Primitive::SubpixelSprite(q) => { q.transformation = matrix.compose(q.transformation); q.content_mask = self.mask(q.content_mask); self.ramp(&mut q.opacity_ramp); }
            Primitive::PolychromeSprite(q) => {
                q.bounds = self.bounds(q.bounds); q.corner_bounds = self.bounds(q.corner_bounds); q.content_mask = self.mask(q.content_mask);
                q.corner_radii = q.corner_radii.map(|v| *v * s); self.ramp(&mut q.opacity_ramp);
            }
            Primitive::Surface(q) => {
                q.bounds = self.bounds(q.bounds); q.content_mask = self.mask(q.content_mask);
                q.corner_radii = q.corner_radii.map(|v| *v * s);
                #[cfg(not(target_os = "windows"))]
                if let PaintSurfaceSource::Backdrop(backdrop) = &mut q.source { backdrop.effect.scale(s); }
            }
            Primitive::NativeView(q) => {
                q.bounds = self.bounds(q.bounds);
                q.content_mask = self.mask(q.content_mask);
            }
            Primitive::Path(q) => {
                q.bounds = self.bounds(q.bounds); q.paint.bounds = self.bounds(q.paint.bounds); q.paint.content_mask = self.mask(q.paint.content_mask);
                q.transform = matrix.compose(q.transform);
            }
        }
        p
    }
}

#[derive(Clone, Copy)]
struct VerticalFade {
    top: f32,
    inverse_height: f32,
    coverage: fn(f32) -> f32,
}

impl VerticalFade {
    fn sample(self, bounds: Bounds<ScaledPixels>) -> f32 {
        (self.coverage)((bounds.center().y.0 - self.top) * self.inverse_height).clamp(0., 1.)
    }
}

#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    css_stacking:crate::css_stacking::StackingCursor,
    css_keys:std::collections::BTreeMap<usize,crate::css_stacking::StackingKey>,
    primitive_order:Vec<(usize,PrimitiveKind,usize)>,
    pub(crate) suppress_paint: bool,
    pub(crate) paint_operations: Vec<PaintOperation>,
    // Original (unfaded) alpha for explicitly retained text runs, in paint order.
    ink_sources: Vec<(usize, f32)>,
    pub(crate) retained_ink_alpha: Option<f32>,
    // Deferred batches can flush after a fade scope has closed. Key the effect
    // by raw operation range so cached ink is never stored with a baked-in fade.
    vertical_fades: Vec<(Range<usize>, VerticalFade)>,
    fade_stack: Vec<usize>,
    primitive_bounds: BoundsTree,
    layer_stack: Vec<usize>,
    layers: VecDeque<Layer>,
    // A transform preserves ordinary paint order. It is not a non-overlapping
    // batch, even when its scale and translation happen to be the identity.
    scope_is_transform: Vec<bool>,
    transforms: SmallVec<[PaintTransform; 2]>,
    transform_batch_depths: SmallVec<[usize; 2]>,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<PaintedPath>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    pub native_views: Vec<PaintNativeView>,
    animations: Vec<SpriteAnimation>,
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.css_stacking.clear();self.css_keys.clear();self.primitive_order.clear();
        self.suppress_paint = false;
        self.paint_operations.clear();
        self.ink_sources.clear();
        self.retained_ink_alpha = None;
        self.vertical_fades.clear();
        self.fade_stack.clear();
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.layers.clear();
        self.scope_is_transform.clear();
        self.transforms.clear();
        self.transform_batch_depths.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.subpixel_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.native_views.clear();
        self.animations.clear();
    }

    /// Inserts a sprite that [`Self::advance_animations`] keeps moving. The
    /// sprite's color is taken as its color before the animation's alpha.
    pub(crate) fn insert_animated_sprite(
        &mut self,
        mut sprite: MonochromeSprite,
        mut animation: SpriteAnimation,
    ) {
        sprite.animation = SpriteAnimationId(self.animations.len() as u32);
        animation.base_color = sprite.color;
        animation.layer_transform = self.transforms.iter().rev().fold(TransformationMatrix::unit(), |matrix, t| {
            TransformationMatrix { rotation_scale: [[t.scale, 0.], [0., t.scale]], translation: [t.translation.x.0, t.translation.y.0] }.compose(matrix)
        });
        if self.try_insert_primitive(sprite.into()) {
            self.animations.push(animation);
        }
    }

    /// How long the window may wait between presents of this scene while only
    /// its animations need a frame: `None` when nothing in it animates, and
    /// zero when an animation wants every frame.
    pub(crate) fn animation_frame_interval(&self) -> Option<Duration> {
        self.animations
            .iter()
            .map(|animation| {
                animation
                    .transformation
                    .min_frame_interval()
                    .unwrap_or_default()
            })
            .min()
    }

    /// Moves every animated sprite to its pose at `elapsed` time on the app's
    /// synced animation clock, without the scene being rebuilt.
    pub(crate) fn advance_animations(&mut self, elapsed: Duration) {
        for animation in &self.animations {
            let Some(sprite) = self.monochrome_sprites.get_mut(animation.sprite_index) else {
                continue;
            };
            let pose = animation.transformation.at(elapsed);
            sprite.transformation = animation.layer_transform.compose(pose.into_matrix(animation.center, animation.scale_factor));
            sprite.color = animation.base_color.opacity(pose.alpha_factor());
        }
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    /// Whether a surface is still adapting to its backdrop, which takes another
    /// present of the same scene.
    #[cfg(not(target_os = "windows"))]
    pub(crate) fn is_adapting_to_backdrop(&self) -> bool {
        self.surfaces.iter().any(|surface| {
            #[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(irrefutable_let_patterns))]
            if let PaintSurfaceSource::Backdrop(backdrop) = &surface.source {
                backdrop.effect.observer().is_some_and(|observer| observer.needs_present())
            } else {
                false
            }
        })
    }

    pub(crate) fn begin_css_stacking(&mut self,style:Option<crate::CssStackingStyle>,isolate:bool)->bool {
        if !self.css_stacking.begin(style,isolate,self.paint_operations.len()){return false}
        self.paint_operations.push(PaintOperation::StartCssStack(style,isolate));true
    }
    pub(crate) fn css_stacking_content(&mut self) {
        if self.css_stacking.active(){self.css_stacking.content();self.paint_operations.push(PaintOperation::CssStackContent);}
    }
    pub(crate) fn end_css_stacking(&mut self) {
        self.css_stacking.end();self.paint_operations.push(PaintOperation::EndCssStack);
    }

    pub fn push_layer(&mut self) {
        self.push_transformed_layer(None);
    }

    /// Starts an ordered transform scope, or a non-overlapping batch for `None`.
    /// Raw operations remain replayable under a new parent transform.
    pub fn push_transformed_layer(&mut self, transform: Option<PaintTransform>) {
        self.scope_is_transform.push(transform.is_some());
        self.paint_operations.push(PaintOperation::StartLayer(transform));
        if let Some(transform) = transform {
            self.transforms.push(transform);
            self.transform_batch_depths.push(self.layer_stack.len());
            return;
        }
        self.layer_stack.push(self.layers.len());
        self.layers.push_back(Layer {
            primitives: SmallVec::new(),
            bounds: Bounds::default(),
            max_kind: PrimitiveKind::Shadow,
            max_shared_kind: PrimitiveKind::NativeView,
            has_native_view: false,
            transforms: self.transforms.clone(),
        });
    }

    pub fn pop_layer(&mut self) {
        if self.scope_is_transform.pop().expect("balanced scene scopes") {
            self.transforms.pop();
            self.transform_batch_depths.pop();
            self.paint_operations.push(PaintOperation::EndLayer);
            return;
        }
        self.layer_stack.pop();
        if self.layer_stack.is_empty() {
            while let Some(layer) = self.layers.pop_front() {
                self.insert_layer(layer);
            }
        }
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    fn insert_layer(&mut self, layer: Layer) {
        if layer.primitives.is_empty() {
            return;
        }
        if layer.has_native_view {
            self.insert_layer_around_native_views(layer);
            return;
        }
        let order =
            self.primitive_bounds
                .insert(layer.bounds, layer.max_kind, layer.max_shared_kind);
        for index in layer.primitives.into_iter().flatten() {
            if let Some(primitive) = self.layer_primitive(index, &layer.transforms) {
                self.push_primitive(primitive, order, index);
            }
        }
    }

    fn layer_primitive(&mut self, index: usize, transforms: &[PaintTransform]) -> Option<Primitive> {
        let PaintOperation::Primitive(primitive) = &self.paint_operations[index] else {
            return None;
        };
        if let Primitive::MonochromeSprite(sprite) = primitive
            && let Some(animation) = self.animations.get_mut(sprite.animation.0 as usize)
        {
            animation.layer_transform = transforms.iter().rev().fold(
                TransformationMatrix::unit(),
                |matrix, t| {
                    TransformationMatrix {
                        rotation_scale: [[t.scale, 0.], [0., t.scale]],
                        translation: [t.translation.x.0, t.translation.y.0],
                    }.compose(matrix)
                },
            );
        }
        Some(transforms.iter().rev().fold(primitive.clone(), |p, t| t.primitive(p)))
    }

    /// Inserts a layer that a native view was painted in.
    ///
    /// A layer's primitives share one place in the drawing order, where they
    /// are drawn by kind and not in the order they were painted. A native
    /// view erases what is drawn before it, so the layer is inserted in parts:
    /// what was painted before each view, the view, and what was painted after.
    fn insert_layer_around_native_views(&mut self, layer: Layer) {
        let mut part = Vec::new();
        for index in layer.primitives.into_iter().flatten() {
            let Some(primitive) = self.layer_primitive(index, &layer.transforms) else {
                continue;
            };
            if primitive.kind() == PrimitiveKind::NativeView {
                self.insert_layer_part(std::mem::take(&mut part));
                self.insert_layer_part(vec![(index, primitive)]);
            } else {
                part.push((index, primitive));
            }
        }
        self.insert_layer_part(part);
    }

    fn insert_layer_part(&mut self, primitives: Vec<(usize, Primitive)>) {
        let Some((_, first)) = primitives.first() else {
            return;
        };
        let mut bounds = first.clipped_bounds();
        let mut max_kind = PrimitiveKind::Shadow;
        let mut max_shared_kind = PrimitiveKind::NativeView;
        for (_, primitive) in &primitives {
            let kind = primitive.kind();
            bounds = bounds.join(&primitive.clipped_bounds());
            max_kind = max_kind.max(kind);
            max_shared_kind = max_shared_kind.min(kind.max_shared_kind());
        }
        let order = self
            .primitive_bounds
            .insert(bounds, max_kind, max_shared_kind);
        for (source, primitive) in primitives {
            self.push_primitive(primitive, order, source);
        }
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        self.try_insert_primitive(primitive.into());
    }

    /// Match the polychrome sprite clip before allocating its atlas tile. An
    /// ancestor transform can bring a sprite into an otherwise disjoint mask.
    pub(crate) fn image_is_visible(
        &self,
        mut bounds: Bounds<ScaledPixels>,
        mut mask: ContentMask<ScaledPixels>,
    ) -> bool {
        if self.suppress_paint {
            return false;
        }
        for transform in self.transforms.iter().rev() {
            bounds = transform.bounds(bounds);
            mask = transform.mask(mask);
        }
        !bounds.intersect(&mask.bounds).is_empty()
    }

    /// Returns whether the primitive was kept, rather than clipped away.
    fn try_insert_primitive(&mut self, mut primitive: Primitive) -> bool {
        if self.suppress_paint { return false; }
        let ink_source = self.retained_ink_alpha.and_then(|factor| {
            let a = primitive.ink_alpha_mut()?;
            let source = *a;
            *a *= factor;
            Some(source)
        });
        let presented = self.transforms.iter().rev().fold(primitive.clone(), |p, t| t.primitive(p));
        let clipped_bounds = presented.clipped_bounds();
        if clipped_bounds.is_empty() {
            return false;
        }
        if self.css_stacking.active(){self.css_keys.insert(self.paint_operations.len(),self.css_stacking.key(self.paint_operations.len()));}

        let kind = primitive.kind();
        let batch_suspended = self.transform_batch_depths.last()
            .is_some_and(|depth| self.layer_stack.len() <= *depth);
        if let Some(&layer) = self.layer_stack.last()
            && !batch_suspended
            && let Some(layer) = self.layers.get_mut(layer)
        {
            layer.bounds = layer.bounds.join(&clipped_bounds);
            layer.max_kind = layer.max_kind.max(kind);
            layer.max_shared_kind = layer.max_shared_kind.min(kind.max_shared_kind());
            layer.has_native_view |= kind == PrimitiveKind::NativeView;
            let index = self.paint_operations.len();
            match layer.primitives.last_mut() {
                Some(range) if range.end == index => range.end += 1,
                _ => layer.primitives.push(index..index + 1),
            }
        } else if !self.layer_stack.is_empty() {
            // A subtree inside an explicit batch still draws above that batch,
            // but each overlapping primitive keeps its original relative order.
            let index = self.paint_operations.len();
            self.layers.push_back(Layer {
                primitives: smallvec::smallvec![index..index + 1],
                bounds: clipped_bounds,
                max_kind: kind,
                max_shared_kind: kind.max_shared_kind(),
                has_native_view: kind == PrimitiveKind::NativeView,
                transforms: self.transforms.clone(),
            });
        } else {
            let order = self
                .primitive_bounds
                .insert(clipped_bounds, kind, kind.max_shared_kind());
            self.push_primitive(presented, order,self.paint_operations.len());
        }
        if let Some(source) = ink_source { self.ink_sources.push((self.paint_operations.len(), source)); }
        self.paint_operations
            .push(PaintOperation::Primitive(primitive));
        true
    }

    /// Begin a vertical coverage curve, in local device coordinates. Sample
    /// each painted primitive independently after applying nested transforms.
    pub fn push_vertical_fade(&mut self, bounds: Bounds<ScaledPixels>, coverage: fn(f32) -> f32) {
        let presented = self.transforms.iter().rev().fold(bounds, |b, t| t.bounds(b));
        self.fade_stack.push(self.vertical_fades.len());
        self.vertical_fades.push((self.len()..usize::MAX, VerticalFade {
            top: presented.top().0,
            inverse_height: presented.size.height.0.max(1.).recip(),
            coverage,
        }));
        self.paint_operations.push(PaintOperation::StartFade(bounds, coverage));
    }

    /// End the innermost vertical coverage curve.
    pub fn pop_vertical_fade(&mut self) {
        let index = self.fade_stack.pop().expect("balanced vertical fades");
        self.vertical_fades[index].0.end = self.len();
        self.paint_operations.push(PaintOperation::EndFade);
    }

    fn push_primitive(&mut self, mut primitive: Primitive, order: DrawOrder, source:usize) {
        for (range, fade) in &self.vertical_fades {
            if !range.contains(&source) { continue; }
            let alpha = fade.sample(primitive.transformation().transform_bounds(*primitive.bounds()));
            match &mut primitive {
                Primitive::Quad(q) => {
                    q.background = q.background.opacity(alpha);
                    q.border_color.a *= alpha;
                }
                Primitive::Shadow(s) => s.color.a *= alpha,
                Primitive::Underline(s) => s.color.a *= alpha,
                Primitive::Path(p) => p.paint.color = p.paint.color.opacity(alpha),
                Primitive::MonochromeSprite(s) => s.color.a *= alpha,
                Primitive::SubpixelSprite(s) => s.color.a *= alpha,
                Primitive::PolychromeSprite(s) => s.opacity *= alpha,
                #[cfg(not(target_os = "windows"))]
                Primitive::Surface(s) => {
                    #[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(irrefutable_let_patterns))]
                    if let PaintSurfaceSource::Backdrop(backdrop) = &mut s.source {
                        backdrop.opacity *= alpha;
                    }
                }
                #[cfg(target_os = "windows")]
                Primitive::Surface(_) => {}
                Primitive::NativeView(_) => {}
            }
        }
        let kind=primitive.kind();
        let index=match kind {PrimitiveKind::Shadow=>self.shadows.len(),PrimitiveKind::Quad=>self.quads.len(),PrimitiveKind::Path=>self.paths.len(),PrimitiveKind::Underline=>self.underlines.len(),PrimitiveKind::MonochromeSprite=>self.monochrome_sprites.len(),PrimitiveKind::SubpixelSprite=>self.subpixel_sprites.len(),PrimitiveKind::PolychromeSprite=>self.polychrome_sprites.len(),PrimitiveKind::Surface=>self.surfaces.len(), PrimitiveKind::NativeView=>self.native_views.len()};
        self.primitive_order.push((source,kind,index));
        match primitive {
            Primitive::Shadow(shadow) => self.shadows.push(Shadow { order, ..shadow }),
            Primitive::Quad(quad) => self.quads.push(Quad { order, ..quad }),
            Primitive::Path(mut path) => {
                path.order = order;
                self.paths.push(path);
            }
            Primitive::Underline(underline) => {
                self.underlines.push(Underline { order, ..underline })
            }
            Primitive::MonochromeSprite(sprite) => self
                .monochrome_sprites
                .push(MonochromeSprite { order, ..sprite }),
            Primitive::SubpixelSprite(sprite) => self
                .subpixel_sprites
                .push(SubpixelSprite { order, ..sprite }),
            Primitive::PolychromeSprite(sprite) => self
                .polychrome_sprites
                .push(PolychromeSprite { order, ..sprite }),
            Primitive::Surface(mut surface) => {
                surface.order = order;
                self.surfaces.push(surface);
            }
            Primitive::NativeView(native_view) => self.native_views.push(PaintNativeView {
                order,
                ..native_view
            }),
        }
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        self.replay_with_ink(range, prev_scene, None)
    }

    pub(crate) fn replay_with_ink(&mut self, range: Range<usize>, prev_scene: &Scene, ink: Option<f32>) {
        let mut marked = prev_scene.ink_sources.partition_point(|&(i,_)| i < range.start);
        for index in range {
            let operation = &prev_scene.paint_operations[index];
            if let Some(&(i, source)) = prev_scene.ink_sources.get(marked)
                && i == index && let PaintOperation::Primitive(p) = operation
            {
                let mut primitive = p.clone();
                let a = primitive.ink_alpha_mut().expect("retained text ink");
                let saved_factor = if source > 0. { *a / source } else { 1. };
                *a = source;
                let outer = self.retained_ink_alpha;
                self.retained_ink_alpha = Some(outer.unwrap_or(1.) * ink.unwrap_or(saved_factor));
                self.try_insert_primitive(primitive);
                self.retained_ink_alpha = outer;
                marked += 1;
                continue;
            }
            match operation {
                PaintOperation::Primitive(primitive) => {
                    // Animation ids index the scene they were inserted into.
                    if let Primitive::MonochromeSprite(sprite) = primitive
                        && let Some(animation) =
                            prev_scene.animations.get(sprite.animation.0 as usize)
                    {
                        self.insert_animated_sprite(*sprite, *animation);
                    } else {
                        self.insert_primitive(primitive.clone());
                    }
                }
                PaintOperation::StartLayer(transform) => self.push_transformed_layer(*transform),
                PaintOperation::EndLayer => self.pop_layer(),
                PaintOperation::StartFade(bounds, coverage) => self.push_vertical_fade(*bounds, *coverage),
                PaintOperation::EndFade => self.pop_vertical_fade(),
                PaintOperation::StartCssStack(style,isolate)=>{self.begin_css_stacking(*style,*isolate);},
                PaintOperation::CssStackContent=>self.css_stacking_content(),
                PaintOperation::EndCssStack=>self.end_css_stacking(),
            }
        }
    }

    pub fn finish(&mut self) {
        debug_assert!(self.layer_stack.is_empty(), "unbalanced scene layers");
        debug_assert!(self.scope_is_transform.is_empty(), "unbalanced scene transforms");
        debug_assert!(self.fade_stack.is_empty(), "unbalanced vertical fades");
        if !self.css_keys.is_empty() {
            let key=|source:usize|self.css_keys.get(&source).cloned().unwrap_or_else(||vec![(source as i64,0,0)]);
            self.primitive_order.sort_by_cached_key(|(source,_,_)|key(*source));
            // Reorder each primitive array into CSS order before assigning batch
            // keys. Equal batch keys then preserve the intended source order.
            for (rank,&(_,kind,index)) in self.primitive_order.iter().enumerate() {
                macro_rules! reorder {($list:expr)=>{{$list[index].order=rank as DrawOrder+1;}};}
                match kind {
                    PrimitiveKind::Shadow=>reorder!(self.shadows),PrimitiveKind::Quad=>reorder!(self.quads),
                    PrimitiveKind::Path=>reorder!(self.paths),
                    PrimitiveKind::Underline=>reorder!(self.underlines),PrimitiveKind::MonochromeSprite=>reorder!(self.monochrome_sprites),PrimitiveKind::SubpixelSprite=>reorder!(self.subpixel_sprites),PrimitiveKind::PolychromeSprite=>reorder!(self.polychrome_sprites),PrimitiveKind::Surface=>reorder!(self.surfaces), PrimitiveKind::NativeView=>reorder!(self.native_views),
                }
            }
            let mut scratch=Vec::new();
            sort_in_place(&mut self.shadows,&mut scratch,|p|(p.order,0));
            sort_in_place(&mut self.quads,&mut scratch,|p|(p.order,0));
            self.paths.sort_by_key(|p|p.order);
            sort_in_place(&mut self.underlines,&mut scratch,|p|(p.order,0));
            sort_in_place(&mut self.monochrome_sprites,&mut scratch,|p|(p.order,0));
            sort_in_place(&mut self.subpixel_sprites,&mut scratch,|p|(p.order,0));
            sort_in_place(&mut self.polychrome_sprites,&mut scratch,|p|(p.order,0));
            self.surfaces.sort_by_key(|p|p.order);
            self.primitive_bounds.clear();
            let mut indices=[0usize;PrimitiveKind::COUNT];
            for (_,kind,index) in &mut self.primitive_order {
                *index=indices[*kind as usize];indices[*kind as usize]+=1;
                macro_rules! batch {($list:expr)=>{{let p=&mut $list[*index];p.order=self.primitive_bounds.insert(p.bounds.intersect(&p.content_mask.bounds),*kind,kind.max_shared_kind());}};}
                match kind {
                    PrimitiveKind::Shadow=>batch!(self.shadows),PrimitiveKind::Quad=>batch!(self.quads),
                    PrimitiveKind::Path=>{let p=&mut self.paths[*index];p.order=self.primitive_bounds.insert(p.bounds.intersect(&p.paint.content_mask.bounds),*kind,kind.max_shared_kind());},
                    PrimitiveKind::Underline=>batch!(self.underlines),PrimitiveKind::MonochromeSprite=>batch!(self.monochrome_sprites),PrimitiveKind::SubpixelSprite=>batch!(self.subpixel_sprites),PrimitiveKind::PolychromeSprite=>batch!(self.polychrome_sprites),PrimitiveKind::Surface=>batch!(self.surfaces), PrimitiveKind::NativeView=>batch!(self.native_views),
                }
            }
        }
        let keys = &mut Vec::new();
        sort_in_place(&mut self.shadows, keys, |shadow| (shadow.order, 0));
        sort_in_place(&mut self.quads, keys, |quad| (quad.order, 0));
        self.paths.sort_by_key(|path| path.order);
        sort_in_place(&mut self.underlines, keys, |underline| (underline.order, 0));
        sort_in_place(&mut self.monochrome_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_in_place(&mut self.subpixel_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        sort_in_place(&mut self.polychrome_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        self.surfaces.sort_by_key(|surface| surface.order);
        self.native_views
            .sort_by_key(|native_view| native_view.order);
        self.keep_first_painted_native_views();

        // Sorting moved the sprites, so animations learn where theirs ended up.
        if !self.animations.is_empty() {
            for (index, sprite) in self.monochrome_sprites.iter().enumerate() {
                if let Some(animation) = self.animations.get_mut(sprite.animation.0 as usize) {
                    animation.sprite_index = index;
                    animation.base_color = sprite.color;
                }
            }
        }
    }

    /// Drops every occurrence of a native view but the one painted first,
    /// because a platform view can only be in one place.
    ///
    /// That is the occurrence whose hitbox takes the view's mouse input. It
    /// isn't always the first in the drawing order, which depends on what each
    /// occurrence overlaps.
    fn keep_first_painted_native_views(&mut self) {
        let native_views = &self.native_views;
        let is_repeated = native_views.iter().enumerate().any(|(index, native_view)| {
            native_views[..index]
                .iter()
                .any(|earlier| earlier.id == native_view.id)
        });
        if !is_repeated {
            return;
        }
        let mut first_painted: Vec<(NativeViewId, HitboxId)> = Vec::new();
        for operation in &self.paint_operations {
            if let PaintOperation::Primitive(Primitive::NativeView(native_view)) = operation
                && !first_painted.iter().any(|(id, _)| *id == native_view.id)
            {
                first_painted.push((native_view.id, native_view.hitbox_id));
            }
        }
        self.native_views
            .retain(|native_view| first_painted.contains(&(native_view.id, native_view.hitbox_id)));
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub fn batches(&self) -> impl Iterator<Item = PrimitiveBatch> + '_ {
        BatchIterator {
            shadows_start: 0,
            shadows_iter: self.shadows.iter().peekable(),
            quads_start: 0,
            quads_iter: self.quads.iter().peekable(),
            paths_start: 0,
            paths_iter: self.paths.iter().peekable(),
            underlines_start: 0,
            underlines_iter: self.underlines.iter().peekable(),
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.monochrome_sprites.iter().peekable(),
            subpixel_sprites_start: 0,
            subpixel_sprites_iter: self.subpixel_sprites.iter().peekable(),
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.polychrome_sprites.iter().peekable(),
            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            native_views_start: 0,
            native_views_iter: self.native_views.iter().peekable(),
        }
    }
}

/// Sorts small `(key, index)` pairs instead of the primitives themselves, then moves each
/// primitive into place once. Primitives are large, so a comparison sort that shuffles them
/// directly spends most of its time copying. Ties keep insertion order, as `sort_by_key`
/// does, because the index is part of what is sorted.
fn sort_in_place<T: Copy>(
    primitives: &mut [T],
    keys: &mut Vec<(u64, u32)>,
    key: impl Fn(&T) -> (u32, u32),
) {
    if primitives.is_sorted_by_key(&key) {
        return;
    }
    keys.clear();
    keys.extend(primitives.iter().enumerate().map(|(index, primitive)| {
        let (major, minor) = key(primitive);
        ((major as u64) << 32 | minor as u64, index as u32)
    }));
    keys.sort_unstable();

    // `keys[target].1` is the source index for `target`. Follow each cycle of that
    // permutation, marking visited slots by pointing them at themselves.
    for start in 0..primitives.len() {
        if keys[start].1 as usize == start {
            continue;
        }
        let displaced = primitives[start];
        let mut target = start;
        loop {
            let source = keys[target].1 as usize;
            keys[target].1 = target as u32;
            if source == start {
                primitives[target] = displaced;
                break;
            }
            primitives[target] = primitives[source];
            target = source;
        }
    }
}

/// The depth step between consecutive quads in a frame with `quad_count` quads.
pub fn quad_depth_scale(quad_count: usize) -> f32 {
    let denominator = (quad_count.min((1 << 24) - 1) + 1).next_power_of_two();
    1.0 / denominator as f32
}

/// Maps a quad's index in [`Scene::quads`] to depth, with greater values closer.
pub fn quad_depth(quad_id: u32, scale: f32) -> f32 {
    ((quad_id + 1) as f32 * scale).min(1.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    Shadow,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    SubpixelSprite,
    PolychromeSprite,
    Surface,
    NativeView,
}

impl PrimitiveKind {
    const COUNT: usize = Self::NativeView as usize + 1;

    /// We guarantee that overlapping primitives are drawn in paint order.
    /// But, to improve GPU draw batching, the renderer sorts primitives that
    /// share a draw order by kind, then by atlas texture, and only then in
    /// paint order. So, a primitive can only share the draw order of the
    /// topmost primitive it overlaps if that primitive's kind is at most the
    /// one returned here. Otherwise, it needs a new draw order.
    fn max_shared_kind(self) -> Self {
        match self {
            Self::MonochromeSprite => Self::Underline,
            Self::SubpixelSprite => Self::MonochromeSprite,
            Self::PolychromeSprite => Self::SubpixelSprite,
            kind => kind,
        }
    }
}

pub(crate) enum PaintOperation {
    Primitive(Primitive),
    StartFade(Bounds<ScaledPixels>, fn(f32) -> f32),
    EndFade,
    StartLayer(Option<PaintTransform>),
    EndLayer,
    StartCssStack(Option<crate::CssStackingStyle>,bool),
    CssStackContent,
    EndCssStack,
}

#[derive(Clone)]
#[expect(missing_docs)]
pub enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(PaintedPath),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    SubpixelSprite(SubpixelSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    NativeView(PaintNativeView),
}

#[expect(missing_docs)]
impl Primitive {
    // Text runs may contain color emoji; independently animated glyphs keep their own clock.
    fn ink_alpha_mut(&mut self) -> Option<&mut f32> {
        match self {
            Self::MonochromeSprite(s) if s.animation == SpriteAnimationId::NONE => Some(&mut s.color.a),
            Self::SubpixelSprite(s) => Some(&mut s.color.a),
            Self::PolychromeSprite(s) => Some(&mut s.opacity),
            _ => None,
        }
    }

    pub(crate) fn kind(&self) -> PrimitiveKind {
        match self {
            Primitive::Shadow(_) => PrimitiveKind::Shadow,
            Primitive::Quad(_) => PrimitiveKind::Quad,
            Primitive::Path(_) => PrimitiveKind::Path,
            Primitive::Underline(_) => PrimitiveKind::Underline,
            Primitive::MonochromeSprite(_) => PrimitiveKind::MonochromeSprite,
            Primitive::SubpixelSprite(_) => PrimitiveKind::SubpixelSprite,
            Primitive::PolychromeSprite(_) => PrimitiveKind::PolychromeSprite,
            Primitive::Surface(_) => PrimitiveKind::Surface,
            Primitive::NativeView(_) => PrimitiveKind::NativeView,
        }
    }

    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::SubpixelSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
            Primitive::NativeView(native_view) => &native_view.bounds,
        }
    }

    fn transformation(&self) -> TransformationMatrix {
        match self {
            Primitive::MonochromeSprite(sprite) => sprite.transformation,
            Primitive::SubpixelSprite(sprite) => sprite.transformation,
            _ => TransformationMatrix::unit(),
        }
    }

    fn clipped_bounds(&self) -> Bounds<ScaledPixels> {
        self.transformation()
            .transform_bounds(*self.bounds())
            .intersect(&self.content_mask().bounds)
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.paint.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::NativeView(native_view) => &native_view.content_mask,
        }
    }
}

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, PaintedPath>>,
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    subpixel_sprites_start: usize,
    subpixel_sprites_iter: Peekable<slice::Iter<'a, SubpixelSprite>>,
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    native_views_start: usize,
    native_views_iter: Peekable<slice::Iter<'a, PaintNativeView>>,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (
                self.paths_iter.peek().map(|path| path.order),
                PrimitiveKind::Path,
            ),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.subpixel_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::SubpixelSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
            (
                self.native_views_iter
                    .peek()
                    .map(|native_view| native_view.order),
                PrimitiveKind::NativeView,
            ),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let first = orders_and_kinds[0];
        let second = orders_and_kinds[1];
        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            (first.1, (second.0.unwrap_or(u32::MAX), second.1))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(shadows_start..shadows_end))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(quads_start..quads_end))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(paths_start..paths_end))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(underlines_start..underlines_end))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::SubpixelSprite => {
                let texture_id = self.subpixel_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.subpixel_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.subpixel_sprites_iter.next();
                while self
                    .subpixel_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.subpixel_sprites_start = sprites_end;
                Some(PrimitiveBatch::SubpixelSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(surfaces_start..surfaces_end))
            }
            PrimitiveKind::NativeView => {
                let native_views_start = self.native_views_start;
                let mut native_views_end = native_views_start + 1;
                self.native_views_iter.next();
                while self
                    .native_views_iter
                    .next_if(|native_view| (native_view.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    native_views_end += 1;
                }
                self.native_views_start = native_views_end;
                Some(PrimitiveBatch::NativeViews(
                    native_views_start..native_views_end,
                ))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
#[allow(missing_docs)]
pub enum PrimitiveBatch {
    Shadows(Range<usize>),
    Quads(Range<usize>),
    Paths(Range<usize>),
    Underlines(Range<usize>),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    SubpixelSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    Surfaces(Range<usize>),
    NativeViews(Range<usize>),
}

impl PrimitiveBatch {
    #[expect(missing_docs)]
    pub fn label(&self) -> String {
        match self {
            Self::Shadows(range) => format!("shadows ({})", range.len()),
            Self::Quads(range) => format!("quads ({})", range.len()),
            Self::Paths(range) => format!("paths ({})", range.len()),
            Self::Underlines(range) => format!("underlines ({})", range.len()),
            Self::MonochromeSprites { texture_id, range } => {
                format!(
                    "monochrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::SubpixelSprites { texture_id, range } => {
                format!(
                    "subpixel sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::PolychromeSprites { texture_id, range } => {
                format!(
                    "polychrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::Surfaces(range) => format!("surfaces ({})", range.len()),
            Self::NativeViews(range) => format!("native views ({})", range.len()),
        }
    }
}

#[derive(Default, Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: Hsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub thickness: ScaledPixels,
    pub wavy: PaddedBool32,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub shape_bounds: Bounds<ScaledPixels>,
    pub shape_corner_radii: Corners<ScaledPixels>,
    pub inset: PaddedBool32,
    pub outset_cutout: PaddedBool32,
    /// Original element bounds, before shadow offset and spread, for CSS outset clipping.
    pub cutout_bounds: Bounds<ScaledPixels>,
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// The smallest bounds that contain `bounds` once it is transformed.
    pub(crate) fn transform_bounds(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        if *self == Self::unit() {
            return bounds;
        }
        let [[xx, xy], [yx, yy]] = self.rotation_scale;
        let [translate_x, translate_y] = self.translation;
        let corners = [
            bounds.origin,
            bounds.top_right(),
            bounds.bottom_left(),
            bounds.bottom_right(),
        ]
        .map(|corner| {
            Point::new(
                ScaledPixels(xx * corner.x.0 + xy * corner.y.0 + translate_x),
                ScaledPixels(yx * corner.x.0 + yy * corner.y.0 + translate_y),
            )
        });
        let [first, rest @ ..] = corners;
        let top_left = rest.iter().fold(first, |min, corner| min.min(corner));
        let bottom_right = rest.iter().fold(first, |max, corner| max.max(corner));
        Bounds::from_corners(top_left, bottom_right)
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

/// A horizontal opacity gradient in logical window coordinates. Reversing the
/// endpoints reverses the gradient without changing glyph coverage or color.
#[derive(Clone, Copy, Debug)]
pub struct GlyphOpacityRamp {
    /// Horizontal start in logical window pixels.
    pub start: Pixels,
    /// Horizontal end in logical window pixels.
    pub end: Pixels,
    /// Coverage multiplier before the start.
    pub start_alpha: f32,
    /// Coverage multiplier beyond the end.
    pub end_alpha: f32,
}

/// Placement of a rasterized glyph relative to its baseline origin.
#[derive(Clone, Copy, Debug)]
pub struct GlyphPaintEffect {
    /// Magnification uses the same atlas entry throughout an animation.
    pub zoom: f32,
    /// Optional opacity gradient sampled in window space.
    pub ramp: Option<GlyphOpacityRamp>,
}

impl Default for GlyphPaintEffect {
    fn default() -> Self {
        Self { zoom: 1.0, ramp: None }
    }
}

impl GlyphPaintEffect {
    pub(crate) fn device_ramp(self, dpi: f32) -> [f32; 4] {
        let Some(ramp) = self.ramp else { return [0.0; 4] };
        let width = (ramp.end - ramp.start).as_f32() * dpi;
        [
            ramp.start.as_f32() * dpi,
            if width.abs() > f32::EPSILON { width.recip() } else { 0.0 },
            ramp.start_alpha - 1.0,
            ramp.end_alpha - ramp.start_alpha,
        ]
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct MonochromeSprite {
    pub order: DrawOrder,
    pub animation: SpriteAnimationId,
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub transformation: TransformationMatrix,
    pub opacity_ramp: [f32; 4],
}

/// Refers to an animation of the scene a sprite is inserted into.
///
/// A single `u32` so it fits the sprite's existing padding and leaves the
/// instance layout unchanged on every backend; renderers ignore it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct SpriteAnimationId(u32);

impl SpriteAnimationId {
    /// No animation.
    pub const NONE: Self = Self(u32::MAX);
}

impl Default for SpriteAnimationId {
    fn default() -> Self {
        Self::NONE
    }
}

/// A [`TimedTransformation`] the window applies to a sprite right before
/// every present, so the scene can be presented again without being redrawn.
#[derive(Copy, Clone, Debug)]
pub(crate) struct SpriteAnimation {
    transformation: TimedTransformation,
    center: Point<Pixels>,
    scale_factor: f32,
    base_color: Hsla,
    sprite_index: usize,
    layer_transform: TransformationMatrix,
}

impl SpriteAnimation {
    pub(crate) fn new(
        transformation: TimedTransformation,
        center: Point<Pixels>,
        scale_factor: f32,
    ) -> Self {
        Self {
            transformation,
            center,
            scale_factor,
            base_color: Hsla::default(),
            sprite_index: usize::MAX,
            layer_transform: TransformationMatrix::unit(),
        }
    }
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct SubpixelSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub transformation: TransformationMatrix,
    pub opacity_ramp: [f32; 4],
}

impl From<SubpixelSprite> for Primitive {
    fn from(sprite: SubpixelSprite) -> Self {
        Primitive::SubpixelSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PolychromeSprite {
    pub order: DrawOrder,
    pub clamp_to_edge: u32,
    pub tile: AtlasTile,
    pub grayscale: PaddedBool32,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub opacity_ramp: [f32; 4],
    /// Fractional source rectangle within the complete atlas tile, in unit UVs.
    pub texture_coordinates: Bounds<f32>,
    /// The element's rounded clip is independent of a contained/repeated tile.
    pub corner_bounds: Bounds<ScaledPixels>,
    /// Projected corners normalized to `bounds`, in triangle-strip order. Keeping
    /// them relative preserves the projection when a cached layer moves or scales.
    #[cfg(not(windows))]
    pub projected_x: [f32; 4],
    #[cfg(not(windows))]
    pub projected_y: [f32; 4],
    /// Homogeneous weights; zero selects the ordinary axis-aligned sprite path.
    #[cfg(not(windows))]
    pub projected_w: [f32; 4],
}

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

/// Color matrix standard used when converting dual-plane `NV12` video frames to RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceColorSpace {
    /// ITU-R BT.709 limited range (standard for HD/FHD/4K video).
    #[default]
    Bt709,
    /// ITU-R BT.601 limited range (legacy SD video).
    Bt601,
}

/// CPU-uploaded RGBA8 or BGRA8 frame backing a GPU surface.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceRgbaFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Row-major `width * height * 4` pixel payload.
    pub pixels: Arc<[u8]>,
    /// True when bytes are ordered `BGRA`, false for `RGBA`.
    pub is_bgra: bool,
    /// Scalar alpha multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Normalized top-left texture coordinate after object-fit cropping.
    pub uv_origin: [f32; 2],
    /// Normalized texture coordinate span after object-fit cropping.
    pub uv_size: [f32; 2],
}

impl SurfaceRgbaFrame {
    /// Creates an opaque `RGBA8` frame covering `[0..1] x [0..1]`.
    pub fn from_rgba(width: u32, height: u32, pixels: Arc<[u8]>) -> Self {
        Self {
            width,
            height,
            pixels,
            is_bgra: false,
            opacity: 1.0,
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
        }
    }
}

/// CPU-uploaded dual-plane `NV12` (`Y` + interleaved `UV`) video frame.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceNv12Frame {
    /// Frame luma width in pixels.
    pub width: u32,
    /// Frame luma height in pixels.
    pub height: u32,
    /// Stride in bytes of each row in `y_plane`.
    pub y_stride: u32,
    /// Stride in bytes of each row in `uv_plane`.
    pub uv_stride: u32,
    /// 8-bit luma plane (`R8_UNORM`).
    pub y_plane: Arc<[u8]>,
    /// 8-bit interleaved chroma plane (`R8G8_UNORM`).
    pub uv_plane: Arc<[u8]>,
    /// Scalar alpha multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// YCbCr-to-RGB matrix standard.
    pub color_space: SurfaceColorSpace,
    /// Normalized top-left texture coordinate after object-fit cropping.
    pub uv_origin: [f32; 2],
    /// Normalized texture coordinate span after object-fit cropping.
    pub uv_size: [f32; 2],
}

/// Raw Direct3D 11 rendering state handed to [`CustomGpuSurface::paint_dx11`]
/// during Windows scene compositing.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Dx11SurfaceContext {
    /// Borrowed `ID3D11Device*` pointer (never null).
    pub device: *mut c_void,
    /// Borrowed `ID3D11DeviceContext*` pointer (never null).
    pub device_context: *mut c_void,
    /// Borrowed `ID3D11RenderTargetView*` for the active scene target.
    pub render_target_view: *mut c_void,
    /// Borrowed `ID3D11DepthStencilView*` for the active scene depth target (nullable).
    pub depth_stencil_view: *mut c_void,
    /// Borrowed `ID3D11ShaderResourceView*` containing a copy of the scene
    /// rendered below this surface (`DXGI_FORMAT_B8G8R8A8_UNORM`), populated
    /// when `needs_backdrop()` returns `true`.
    pub backdrop_srv: *mut c_void,
    /// Borrowed `ID3D11Texture2D*` backing `backdrop_srv` (nullable).
    pub backdrop_texture: *mut c_void,
    /// Monotonic renderer-local generation for the current backdrop snapshot.
    /// Consecutive shareable surfaces receive the same value.
    pub backdrop_frame_id: u64,
    /// Render target width in physical pixels.
    pub viewport_width: u32,
    /// Render target height in physical pixels.
    pub viewport_height: u32,
    /// Surface bounds in physical device pixels.
    pub bounds: Bounds<ScaledPixels>,
    /// Active scissor/clip rectangle in physical device pixels.
    pub content_mask: ContentMask<ScaledPixels>,
    /// Clamped corner radii in physical device pixels.
    pub corner_radii: Corners<ScaledPixels>,
    /// Active GPUI draw-cursor depth in `[0.0, 1.0]`.
    pub depth: f32,
}

// SAFETY: Dx11SurfaceContext is a transient synchronous draw-time descriptor passed
// strictly on the DirectX renderer thread; it never escapes `paint_dx11`.
unsafe impl Send for Dx11SurfaceContext {}

/// Custom effect hook. DX11 executes inline; other renderers record GPUI primitives.
pub trait CustomGpuSurface: Send + Sync + Debug {
    /// Returns `true` when the surface reads pixels rendered beneath it (e.g.
    /// Liquid Glass refraction or backdrop blur).
    fn needs_backdrop(&self) -> bool {
        false
    }

    /// Returns true when consecutive instances can reuse the same backdrop
    /// snapshot for the current scene frame. Effects that mutate the scene
    /// while painting should keep the default `false` value.
    fn can_share_backdrop(&self) -> bool {
        false
    }

    /// Returns true while the surface has GPU work to collect on a later present.
    /// The window can present the existing scene without rebuilding its layout.
    fn needs_follow_up_frame(&self) -> bool {
        false
    }

    /// A decorative surface may be omitted if the backdrop or its effect cannot be drawn.
    /// A skipped effect never suppresses later primitives such as interactive dialog controls.
    fn is_optional(&self) -> bool {
        false
    }

    /// Executes custom DX11 passes and composites the result onto `ctx.render_target_view`.
    #[cfg(windows)]
    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> anyhow::Result<()>;

    /// Record an effect into the current clipped, transformed paint layer.
    #[cfg(not(windows))]
    fn paint_gpui(&self, window: &mut crate::Window, bounds: Bounds<Pixels>, corners: Corners<Pixels>);
}

/// Content backing a Windows [`PaintSurface`] primitive.
#[cfg(target_os = "windows")]
#[derive(Clone, Debug, Default)]
pub enum WindowsSurfaceSource {
    /// No-op surface.
    #[default]
    Empty,
    /// Uploaded `RGBA8`/`BGRA8` image frame rendered through the rounded-rect shader.
    RgbaFrame(SurfaceRgbaFrame),
    /// Uploaded `NV12` video frame converted and clipped on the GPU.
    Nv12Frame(SurfaceNv12Frame),
    /// Custom DX11 multi-pass / shader hook executed in scene order.
    Custom(Arc<dyn CustomGpuSurface>),
}

/// Content backing a [`PaintSurface`] primitive outside of Windows.
#[cfg(not(target_os = "windows"))]
#[derive(Clone, Debug)]
pub enum PaintSurfaceSource {
    /// A video frame.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    CoreVideo(objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>),
    /// An effect computed from the pixels already painted below the surface.
    Backdrop(crate::PaintBackdrop),
}

#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    #[cfg(not(target_os = "windows"))]
    pub source: PaintSurfaceSource,
    #[cfg(target_os = "windows")]
    pub source: WindowsSurfaceSource,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

/// Where a platform view shows through the scene.
///
/// The view sits beneath the window's rendered content, so the renderer
/// erases everything painted earlier within these bounds, and everything
/// painted later covers the view. The view is therefore treated as opaque.
#[derive(Clone, Copy, Debug)]
pub struct PaintNativeView {
    /// The view's position among the scene's other primitives.
    pub order: DrawOrder,
    /// The view these bounds belong to.
    pub id: NativeViewId,
    /// The hitbox that decides whether a mouse position reaches the view.
    pub hitbox_id: HitboxId,
    /// Where the view is laid out, before clipping.
    pub bounds: Bounds<ScaledPixels>,
    /// The clip applied to the view.
    pub content_mask: ContentMask<ScaledPixels>,
    /// The color to show where the view has not caught up with these bounds,
    /// or a transparent color for none.
    pub background: Hsla,
}

impl From<PaintNativeView> for Primitive {
    fn from(native_view: PaintNativeView) -> Self {
        Primitive::NativeView(native_view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathCurve {
    pub p0: Point<f32>,
    pub p1: Point<f32>,
    pub a: Point<f32>,
    pub b: Point<f32>,
    pub sign: f32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathPaint {
    /// The path's bounds, in device pixels.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Background,
    pub even_odd: PaddedBool32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathTile {
    pub paint: u32,
    pub curve_start: u32,
    pub curve_count: u32,
    pub backdrop: i32,
    pub top_left: Point<f32>,
    pub bottom_right: Point<f32>,
    pub reference: Point<f32>,
    pub curves_top_left: Point<f32>,
    pub curves_bottom_right: Point<f32>,
}

#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub struct PaintedPath {
    order: DrawOrder,
    bounds: Bounds<ScaledPixels>,
    tiles: Rc<PathTiles>,
    paint: PathPaint,
    transform: TransformationMatrix,
}

#[expect(missing_docs)]
impl PaintedPath {
    /// Bins `path` into tiles, to be filled with `color` within `content_mask`.
    pub fn new(
        path: Path,
        scale_factor: f32,
        content_mask: ContentMask<Pixels>,
        color: Background,
    ) -> Self {
        let content_mask = content_mask.scale(scale_factor);
        let mut tiles = path.bin(scale_factor);
        tiles.retain_visible(content_mask.bounds);
        let paint = PathPaint {
            bounds: tiles.bounds(),
            content_mask,
            color,
            even_odd: path.even_odd().into(),
            pad: 0,
        };
        Self {
            order: 0,
            bounds: tiles.painted_bounds(),
            tiles: Rc::new(tiles),
            paint,
            transform: TransformationMatrix::unit(),
        }
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.tiles().len()
    }

    pub fn append_to(
        &self,
        paints: &mut Vec<PathPaint>,
        curves: &mut Vec<PathCurve>,
        tiles: &mut Vec<PathTile>,
    ) {
        let paint_index = paints.len() as u32;
        let curve_start = curves.len() as u32;
        paints.push(self.paint);
        let s = self.transform.rotation_scale[0][0];
        let t = Point::new(self.transform.translation[0], self.transform.translation[1]);
        let point = |p: Point<f32>| p * s + t;
        curves.extend(self.tiles.curves().iter().map(|c| PathCurve { p0: point(c.p0), p1: point(c.p1), a: c.a * s, b: c.b * s, ..*c }));
        tiles.extend(self.tiles.tiles().iter().map(|tile| PathTile {
            paint: paint_index,
            curve_start: curve_start + tile.curve_start,
            top_left: point(tile.top_left), bottom_right: point(tile.bottom_right), reference: point(tile.reference),
            curves_top_left: point(tile.curves_top_left), curves_bottom_right: point(tile.curves_bottom_right),
            ..*tile
        }));
    }
}

impl From<PaintedPath> for Primitive {
    fn from(path: PaintedPath) -> Self {
        Primitive::Path(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{point, size};

    fn square(x: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(10.), ScaledPixels(10.)),
        }
    }

    fn quad(x: f32) -> Quad {
        Quad {
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            ..Default::default()
        }
    }

    fn underline(x: f32) -> Underline {
        Underline {
            order: 0,
            pad: 0,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            color: Hsla::default(),
            thickness: ScaledPixels(1.),
            wavy: false.into(),
        }
    }

    fn batch_labels(scene: &mut Scene) -> Vec<String> {
        scene.finish();
        scene.batches().map(|batch| batch.label()).collect()
    }

    #[test]
    fn a_native_view_in_a_layer_is_covered_by_what_the_layer_paints_after_it() {
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id: HitboxId::placeholder(),
            bounds: square(0.),
            content_mask: ContentMask { bounds: square(0.) },
            background: Hsla::default(),
        });
        scene.insert_primitive(quad(0.));
        // A quad beside the view shares nothing with it, so it isn't held back.
        scene.insert_primitive(quad(20.));
        scene.pop_layer();
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "native views (1)", "quads (2)"]
        );
    }

    #[test]
    fn a_native_view_painted_twice_is_kept_where_it_was_painted_first() {
        let native_view = |hitbox_id: HitboxId, x: f32| PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            background: Hsla::default(),
        };
        let first_hitbox = HitboxId::placeholder();
        let second_hitbox = first_hitbox.next();
        let mut scene = Scene::default();
        // The quad can't be drawn with the underline it covers, so the first
        // occurrence, painted over both, is drawn after the second, which
        // overlaps nothing.
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(native_view(first_hitbox, 0.));
        scene.insert_primitive(native_view(second_hitbox, 20.));
        scene.finish();

        let shown = scene
            .native_views
            .iter()
            .map(|native_view| native_view.bounds)
            .collect::<Vec<_>>();
        assert_eq!(shown, [square(0.)]);
    }

    #[test]
    fn layers_are_drawn_in_paint_order() {
        // A quad painted after a layer goes above it.
        let mut scene = Scene::default();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(5.));
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "underlines (2)", "quads (1)"]
        );

        // A layer goes above the layer painted before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
    }

    #[test]
    fn nested_layers_are_drawn_above_their_parents() {
        // A layer has one draw order, so what it paints after a nested layer
        // still goes below that layer.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (2)", "quads (1)"]);

        // The same holds when the nested layer shares its parent's order.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(8.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["quads (3)"]);
        assert_eq!(
            scene
                .quads
                .iter()
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>(),
            [square(0.), square(8.), square(5.)]
        );

        // A layer goes above the layers nested in the layer before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
    }
}
