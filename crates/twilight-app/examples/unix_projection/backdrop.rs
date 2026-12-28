//! Backdrop blur and Liquid Glass, checked against what they should compute.
use gpui::{prelude::*, *};
use image::RgbaImage;
use std::{path::Path, sync::Arc};
use twilight_gpu_fx::{
    LiquidGlassSettings, LiquidGlassSurface, LiquidGlassSurfaceParams, MaterialTone,
    backdrop_blur::{BackdropBlurCache, BackdropBlurSurface},
};

const BLUR: f32 = 8.;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Red on the left and blue on the right of `edge`.
fn paint_edge(w: &mut Window, area: Bounds<Pixels>, edge: f32) {
    w.paint_quad(fill(area, rgb(0xff0000)));
    let right = Bounds::from_corners(point(px(edge), area.top()), area.bottom_right());
    w.paint_quad(fill(right, rgb(0x0000ff)));
}

fn paint_filter(w: &mut Window, area: Bounds<Pixels>, sigma: f32, radius: f32, saturation: f32, isolated: bool) {
    let d = w.scale_factor();
    let effect = BackdropBlurSurface::new(sigma * d, BackdropBlurCache)
        .rounded_filter(radius * d, saturation)
        .clamp_to_bounds(isolated);
    w.paint_custom_surface(area, Corners::default(), Arc::new(effect));
}

fn glass(app_tone: MaterialTone, strength: f32, adaptive: bool) -> Arc<LiquidGlassSurface> {
    let mut settings = LiquidGlassSettings { adaptive_tone: adaptive, follow_pointer: false, ..Default::default() };
    for theme in [&mut settings.light, &mut settings.dark] {
        theme.displacement_scale = strength;
        theme.specular_opacity = 0.;
    }
    Arc::new(LiquidGlassSurface::new(LiquidGlassSurfaceParams { settings, app_tone, ..Default::default() }))
}

struct Backdrops {
    lens: Arc<LiquidGlassSurface>,
    flat: Arc<LiquidGlassSurface>,
    adaptive: Arc<LiquidGlassSurface>,
}

impl Render for Backdrops {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let surfaces = [&self.lens, &self.flat, &self.adaptive].map(Arc::clone);
        let paint = move |_: Bounds<Pixels>, _: (), w: &mut Window, _: &mut App| {
            let [lens, flat, adaptive] = surfaces;
            // A rounded blur across an edge, with an opaque control on top of it.
            paint_edge(w, rect(0., 0., 200., 200.), 100.);
            paint_filter(w, rect(20., 20., 160., 160.), BLUR, 24., 1., false);
            w.paint_quad(fill(rect(80., 60., 40., 10.), rgb(0x00ff00)));

            // Black tiles beside white: only the first may take in its neighbour.
            w.paint_quad(fill(rect(210., 0., 180., 200.), rgb(0xffffff)));
            for (y, isolated) in [(10., false), (110., true)] {
                let tile = rect(260., y, 80., 80.);
                w.paint_quad(fill(tile, rgb(0x000000)));
                paint_filter(w, tile, BLUR, 0., 1., isolated);
            }

            // Saturation needs no blur.
            paint_edge(w, rect(400., 0., 200., 200.), 500.);
            paint_filter(w, rect(420., 20., 160., 160.), 0., 0., 0., false);

            // The same panels with and without a lens, over an edge just inside their rim.
            for (x, surface) in [(0., lens), (200., flat)] {
                paint_edge(w, rect(x, 200., 200., 200.), x + 34.);
                w.paint_custom_surface(rect(x + 20., 220., 160., 160.), Corners::all(px(32.)), surface);
            }

            // Light glass turns dark over a bright backdrop.
            w.paint_quad(fill(rect(400., 200., 200., 200.), rgb(0xffffff)));
            w.paint_custom_surface(rect(420., 220., 160., 160.), Corners::all(px(24.)), adaptive);
        };
        div().size_full().bg(rgb(0x101010)).child(canvas(|_, _, _| (), paint).size_full())
    }
}

/// The share of an edge's left side a Gaussian sees from `distance` to its right.
fn left_share(distance: f32) -> f32 {
    let step = 0.05;
    let weight = |x: f32| (-0.5 * x * x).exp() / std::f32::consts::TAU.sqrt();
    let mut share = 0.;
    let mut x = distance / BLUR;
    while x < 6. {
        share += weight(x + 0.5 * step) * step;
        x += step;
    }
    share
}

pub fn check(cx: &mut App, output: Option<&Path>) {
    let options = WindowOptions {
        show: false,
        focus: false,
        window_bounds: Some(WindowBounds::Windowed(rect(0., 0., 600., 400.))),
        ..Default::default()
    };
    let handle = cx
        .open_window_sync(options, |_, cx| {
            cx.new(|_| Backdrops {
                lens: glass(MaterialTone::Dark, 100., false),
                flat: glass(MaterialTone::Dark, 0., false),
                adaptive: glass(MaterialTone::Light, 100., true),
            })
        })
        .unwrap();
    let adaptive = handle.update(cx, |view, _, _| view.adaptive.clone()).unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        let _ = w.draw(cx);
        let first = w.render_to_image().unwrap();
        // The scene is unchanged; the sample taken by the first frame is not.
        let second = w.render_to_image().unwrap();
        if let Some(path) = output {
            first.save(path).unwrap();
            second.save(path.with_extension("adapted.png")).unwrap();
        }
        let d = w.scale_factor();
        let read = |image: &RgbaImage, x: f32, y: f32| {
            image.get_pixel((x * d) as u32, (y * d) as u32).0.map(f32::from)
        };
        let pixel = |x: f32, y: f32| read(&first, x, y);

        for x in [70., 84., 92., 96., 99., 100., 104., 110., 120., 135.] {
            let [red, green, blue, _] = pixel(x, 120.);
            let expected = 255. * left_share(((x * d).floor() + 0.5) / d - 100.);
            assert!(
                (red - expected).abs() < 5. && (red + blue - 255.).abs() < 4.,
                "blurred edge at {x}: red {red}, blue {blue}, expected {expected}"
            );
            assert!(green < 1.5, "a control above the blur leaked into it: {green}");
        }
        assert_eq!(pixel(100., 65.)[..3], [0., 255., 0.], "control above the blur");
        assert_eq!(pixel(23., 23.)[..3], [255., 0., 0.], "outside the rounded corner");
        assert_eq!(pixel(98., 15.)[..3], [255., 0., 0.], "outside the blurred area");

        assert!(pixel(262., 50.)[0] > 60., "a plain blur takes in its surroundings");
        assert!(pixel(262., 150.)[0] < 1.5, "an isolated blur does not");

        for (x, luma) in [(460., 0.213 * 255.), (540., 0.072 * 255.)] {
            let color = pixel(x, 100.);
            assert!(color[..3].iter().all(|channel| (channel - luma).abs() < 2.), "grey at {x}: {color:?}");
        }

        // Just inside the rim the flat panel shows what is below it, while the
        // lens looks past the edge.
        let [bent, plain] = [pixel(24., 300.), pixel(224., 300.)];
        assert!(plain[0] > plain[2] + 30., "undistorted rim: {plain:?}");
        assert!(bent[2] > bent[0] + 30., "refracted rim: {bent:?}");
        let [bent, plain] = [pixel(110., 300.), pixel(310., 300.)];
        assert!(bent.iter().zip(plain).all(|(a, b)| (a - b).abs() < 2.), "the lens is only at the rim");
        assert_eq!(pixel(21., 221.)[..3], [255., 0., 0.], "outside the glass corner");

        let luminance = adaptive.sampled_luminance().expect("the backdrop was sampled");
        assert!(luminance > 0.95, "sampled a white backdrop: {luminance}");
        let [before, after] = [&first, &second].map(|image| read(image, 500., 300.)[1]);
        assert!(before > 200. && after < before - 40., "adaptive tone: {before} then {after}");
    })
    .unwrap();
}
