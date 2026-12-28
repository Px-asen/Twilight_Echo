//! The pass plan behind backdrop effects on Metal and Vulkan. The pixels it
//! produces are checked by the `unix_projection` example.
#![cfg(not(windows))]

use gpui::{
    BackdropEffect, BackdropFilter, BackdropFrame, BackdropGlass, BackdropObserver, BackdropPlan,
    BackdropShader, BackdropTexture, Bounds, ContentMask, Corners, PaintBackdrop, PaintSurface,
    PaintSurfaceSource, PaintTransform, Point, Quad, ScaledPixels, Scene, point, size,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const VIEWPORT: [u32; 2] = [800, 600];

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(width), ScaledPixels(height)),
    )
}

fn surface(area: Bounds<ScaledPixels>, effect: BackdropEffect) -> PaintSurface {
    PaintSurface {
        order: 0,
        bounds: area,
        content_mask: ContentMask { bounds: bounds(0., 0., 800., 600.) },
        corner_radii: Corners::all(ScaledPixels(12.)),
        source: PaintSurfaceSource::Backdrop(PaintBackdrop { effect, opacity: 1. }),
    }
}

// Apple targets also have a video source; elsewhere the pattern always matches.
#[allow(irrefutable_let_patterns)]
fn painted_backdrop(surface: &PaintSurface) -> &PaintBackdrop {
    let PaintSurfaceSource::Backdrop(backdrop) = &surface.source else {
        panic!("still a backdrop")
    };
    backdrop
}

fn filter(sigma: f32, saturation: f32) -> BackdropEffect {
    BackdropEffect::Filter(BackdropFilter { sigma, saturation, clamp_to_bounds: false })
}

fn glass(blur: f32) -> BackdropGlass {
    BackdropGlass {
        blur,
        blur_weight: 0.8,
        refraction: [12., 11., 10.],
        shift: [3., -2.],
        light_angle: 0.,
        saturation: 1.2,
        contrast: 0.6,
        brightness: 1.1,
        specular: 0.4,
        tint: [1., 1., 1., 0.04],
    }
}

fn plan(area: Bounds<ScaledPixels>, effect: BackdropEffect) -> Option<BackdropPlan> {
    surface(area, effect).backdrop_plan(VIEWPORT)
}

/// Passes must read what an earlier one wrote, inside the part it wrote.
fn assert_chain(plan: &BackdropPlan) {
    let mut written = vec![(BackdropTexture::CAPTURE, [plan.capture.width, plan.capture.height])];
    let size_of = |written: &[(BackdropTexture, [u32; 2])], texture| {
        written.iter().rev().find(|(t, _)| *t == texture).expect("read before write").1
    };
    for (target, pass) in &plan.passes {
        assert_ne!(*target, pass.source, "a pass cannot read its own target");
        assert_ne!(*target, BackdropTexture::CAPTURE, "the sharp backdrop must survive");
        let source = size_of(&written, pass.source);
        let limits = pass.uniforms[3];
        assert!(limits[0] >= 0.5 && limits[1] >= 0.5);
        assert!(limits[2] <= source[0] as f32 - 0.5 && limits[3] <= source[1] as f32 - 0.5);
        assert!(limits[0] <= limits[2] && limits[1] <= limits[3]);
        written.push((*target, pass.size));
    }
    let source = size_of(&written, plan.composite.source);
    assert!(plan.composite.uniforms[3][2] <= source[0] as f32 - 0.5);
    assert_eq!(plan.composite.size, VIEWPORT);
    let capture = plan.capture;
    assert!(capture.x + capture.width <= VIEWPORT[0] && capture.y + capture.height <= VIEWPORT[1]);
}

#[test]
fn surfaces_that_change_nothing_are_left_out() {
    let area = bounds(100., 100., 200., 80.);
    assert!(plan(area, filter(0., 1.)).is_none());
    assert!(plan(bounds(900., 100., 200., 80.), filter(8., 1.)).is_none());
    assert!(plan(bounds(100., 100., 0., 80.), filter(8., 1.)).is_none());
    let mut faded = surface(area, filter(8., 1.));
    faded.source =
        PaintSurfaceSource::Backdrop(PaintBackdrop { effect: filter(8., 1.), opacity: 0. });
    assert!(faded.backdrop_plan(VIEWPORT).is_none());
    let mut clipped = surface(area, filter(8., 1.));
    clipped.content_mask.bounds = bounds(300., 0., 100., 600.);
    assert!(clipped.backdrop_plan(VIEWPORT).is_none());
}

#[test]
fn every_blur_strength_forms_a_readable_chain() {
    for sigma in [0., 0.4, 2., 4., 4.1, 8., 9., 18., 40., 90., 300., 9000.] {
        for area in [bounds(100., 100., 200., 80.), bounds(-20., 590., 900., 40.), bounds(799., 0., 1., 1.)] {
            assert_chain(&plan(area, filter(sigma, 1.4)).unwrap());
        }
    }
    for blur in [0., 3., 5., 16., 40.] {
        for area in [bounds(100., 100., 200., 80.), bounds(0., 540., 800., 60.)] {
            let plan = plan(area, BackdropEffect::Glass(glass(blur))).unwrap();
            assert_chain(&plan);
            assert_eq!(plan.composite.shader, BackdropShader::Glass);
        }
    }
}

#[test]
fn the_gaussian_keeps_brightness_and_reaches_three_sigma() {
    let plan = plan(bounds(300., 300., 100., 80.), filter(18., 1.)).unwrap();
    // Three reductions, then one pass per axis at an eighth of the resolution.
    assert_eq!(plan.passes.len(), 5);
    let kernel = &plan.passes[3].1.uniforms;
    let pairs = [kernel[8], kernel[9], kernel[10]];
    let sum: f32 = pairs.iter().map(|pair| pair[1] + pair[3]).sum();
    assert!((kernel[7][2] + 2. * sum - 1.).abs() < 1e-5, "weights must add up to one");
    assert_eq!([kernel[7][0], kernel[7][1]], [1., 0.]);
    let capture = plan.capture;
    assert!(capture.x + 54 <= 300 && capture.x + capture.width >= 454);
    assert!(capture.y + 54 <= 300 && capture.y + capture.height >= 434);
}

#[test]
fn reductions_stay_in_phase_while_a_surface_moves() {
    for step in 0..40 {
        let area = bounds(200. + step as f32 * 0.7, 210., 173., 61.);
        let plan = plan(area, filter(30., 1.)).unwrap();
        assert_eq!((plan.capture.x % 8, plan.capture.y % 8), (0, 0));
        assert_eq!((plan.capture.width % 8, plan.capture.height % 8), (0, 0));
    }
}

#[test]
fn an_isolated_blur_reads_no_neighbouring_pixels() {
    let area = bounds(100.4, 50., 61.2, 40.);
    let effect = BackdropFilter { sigma: 12., saturation: 1., clamp_to_bounds: true };
    let plan = plan(area, BackdropEffect::Filter(effect)).unwrap();
    assert_chain(&plan);
    let [left, top, right, bottom] = plan.passes[0].1.uniforms[3];
    let origin = [plan.capture.x as f32, plan.capture.y as f32];
    assert_eq!([left + origin[0], top + origin[1]], [101.5, 50.5]);
    assert_eq!([right + origin[0], bottom + origin[1]], [160.5, 89.5]);
}

#[test]
fn glass_captures_everything_its_lens_and_diffusion_can_reach() {
    let sharp = plan(bounds(300., 300., 100., 80.), BackdropEffect::Glass(glass(0.))).unwrap();
    assert!(sharp.passes.is_empty());
    assert_eq!(sharp.composite.uniforms[13][3], 0., "nothing diffused to mix in");
    assert!(sharp.capture.x <= 300 - 15 && sharp.capture.x + sharp.capture.width >= 415);

    let soft = plan(bounds(300., 300., 100., 80.), BackdropEffect::Glass(glass(5.))).unwrap();
    let shaders: Vec<_> = soft.passes.iter().map(|(_, pass)| pass.shader).collect();
    assert_eq!(shaders, [BackdropShader::KawaseDown, BackdropShader::KawaseDown, BackdropShader::KawaseUp]);
    assert!(soft.capture.width > sharp.capture.width);
}

fn quad(x: f32) -> Quad {
    let area = bounds(x, 0., 300., 300.);
    Quad {
        bounds: area,
        content_mask: ContentMask { bounds: area },
        background: gpui::red().into(),
        ..Default::default()
    }
}

#[test]
fn quads_above_a_surface_are_drawn_after_it_reads_the_frame() {
    let mut scene = Scene::default();
    scene.insert_primitive(quad(0.));
    scene.insert_primitive(surface(bounds(10., 10., 100., 100.), filter(8., 1.)));
    scene.insert_primitive(quad(0.));
    scene.insert_primitive(quad(0.));
    scene.insert_primitive(surface(bounds(20., 20., 100., 100.), BackdropEffect::Glass(glass(5.))));
    scene.finish();

    let frame = BackdropFrame::new(&scene, VIEWPORT);
    assert_eq!(frame.plans.len(), 2);
    let segments: Vec<_> = frame.segments.iter().map(|s| (s.backdrop, s.quads.clone())).collect();
    assert_eq!(segments, [(None, 0..1), (Some(0), 1..3), (Some(1), 3..3)]);
    let batches: usize = frame.segments.iter().map(|segment| segment.batch_count).sum();
    assert_eq!(batches, scene.batches().count());

    let sizes = frame.scratch_sizes();
    for plan in &frame.plans {
        let capture = sizes[BackdropTexture::CAPTURE.index()];
        assert!(plan.capture.width <= capture[0] && plan.capture.height <= capture[1]);
        for (target, pass) in &plan.passes {
            let size = sizes[target.index()];
            assert!(pass.size[0] <= size[0] && pass.size[1] <= size[1]);
        }
    }

    let mut plain = Scene::default();
    plain.insert_primitive(quad(0.));
    plain.finish();
    let frame = BackdropFrame::new(&plain, VIEWPORT);
    assert!(frame.plans.is_empty());
    assert_eq!(frame.segments.len(), 1);
    assert_eq!(frame.segments[0].quads, 0..1);
}

#[test]
fn scratch_textures_are_kept_while_they_fit() {
    use gpui::scratch_texture_size as resize;
    assert_eq!(resize([0, 0], [0, 0], 4096), None);
    assert_eq!(resize([0, 0], [100, 30], 4096), Some([128, 64]));
    assert_eq!(resize([128, 64], [127, 64], 4096), None);
    assert_eq!(resize([128, 64], [129, 64], 4096), Some([192, 64]));
    assert_eq!(resize([1024, 1024], [100, 30], 4096), Some([128, 64]));
    assert_eq!(resize([128, 64], [0, 0], 4096), Some([0, 0]));
    assert_eq!(resize([0, 0], [4090, 10], 4096), Some([4096, 64]));
}

#[test]
fn transforms_and_fades_apply_to_the_effect() {
    let mut scene = Scene::default();
    scene.push_transformed_layer(Some(PaintTransform {
        scale: 0.5,
        translation: Point::default(),
        clip: ContentMask { bounds: bounds(0., 0., 800., 600.) },
    }));
    scene.push_vertical_fade(bounds(0., 0., 800., 600.), |_| 0.25);
    scene.insert_primitive(surface(bounds(100., 100., 200., 80.), filter(8., 1.)));
    scene.insert_primitive(surface(bounds(100., 100., 200., 80.), BackdropEffect::Glass(glass(5.))));
    scene.pop_vertical_fade();
    scene.pop_layer();
    scene.finish();

    let [blur, lens] = &scene.surfaces[..] else { panic!("both surfaces are kept") };
    assert_eq!(blur.bounds, bounds(50., 50., 100., 40.));
    assert_eq!(blur.corner_radii, Corners::all(ScaledPixels(6.)));
    let blur = painted_backdrop(blur);
    let BackdropEffect::Filter(filter) = &blur.effect else { panic!("still a filter") };
    assert_eq!((filter.sigma, blur.opacity), (4., 0.25));
    let lens = painted_backdrop(lens);
    let BackdropEffect::Glass(material) = &lens.effect else { panic!("still glass") };
    assert_eq!(material.refraction, [6., 5.5, 5.]);
    assert_eq!((material.shift, material.blur), ([1.5, -1.], 5.));
}

#[derive(Debug, Default)]
struct Watcher {
    dark: AtomicBool,
    waiting: AtomicBool,
    failures: AtomicUsize,
}

impl BackdropObserver for Watcher {
    fn material(&self) -> usize {
        usize::from(self.dark.load(Ordering::Relaxed))
    }
    fn begin_sample(&self) -> bool {
        !self.waiting.swap(true, Ordering::Relaxed)
    }
    fn finish_sample(&self, rgba: Option<&[u8]>) {
        self.waiting.store(false, Ordering::Relaxed);
        match rgba {
            Some(rgba) => self.dark.store(rgba[0] > 128, Ordering::Relaxed),
            None => _ = self.failures.fetch_add(1, Ordering::Relaxed),
        }
    }
    fn needs_present(&self) -> bool {
        self.waiting.load(Ordering::Relaxed)
    }
}

#[test]
fn a_sample_is_answered_exactly_once_even_when_its_frame_is_lost() {
    let watcher = Arc::new(Watcher::default());
    let dark = BackdropGlass { brightness: 0.5, ..glass(5.) };
    let glass = surface(
        bounds(100., 100., 200., 80.),
        BackdropEffect::AdaptiveGlass { materials: [glass(5.), dark], observer: watcher.clone() },
    );

    let first = glass.backdrop_plan(VIEWPORT).unwrap();
    assert!(first.sample.is_some());
    assert_eq!(first.composite.uniforms[13][1], 1.1);
    let second = glass.backdrop_plan(VIEWPORT).unwrap();
    assert!(second.sample.is_none(), "one sample at a time");
    drop(first);
    assert_eq!(watcher.failures.load(Ordering::Relaxed), 1);
    assert!(!watcher.needs_present());

    let (_, sample) = glass.backdrop_plan(VIEWPORT).unwrap().sample.unwrap();
    sample.finish(&[255; 256]);
    assert_eq!(watcher.failures.load(Ordering::Relaxed), 1);
    assert_eq!(glass.backdrop_plan(VIEWPORT).unwrap().composite.uniforms[13][1], 0.5);
}
