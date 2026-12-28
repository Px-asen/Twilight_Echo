//! Exercise the actual paint scene: raw cache replay, nested scale and fixed ancestor clips.
use gpui::{Bounds, ContentMask, PaintTransform, Quad, ScaledPixels, Scene, point, size};
fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(w), ScaledPixels(h)),
    )
}
fn transform(scale: f32, x: f32, y: f32) -> PaintTransform {
    PaintTransform {
        scale,
        translation: point(ScaledPixels(x), ScaledPixels(y)),
        clip: ContentMask {
            bounds: bounds(0., 0., 200., 200.),
        },
    }
}
fn quad() -> Quad {
    Quad {
        bounds: bounds(20., 30., 100., 40.),
        content_mask: ContentMask {
            bounds: bounds(0., 0., 200., 200.),
        },
        border_widths: gpui::Edges::all(ScaledPixels(2.)),
        corner_radii: gpui::Corners::all(ScaledPixels(10.)),
        ..Default::default()
    }
}
#[test]
fn fade_tracks_transformed_ink_and_never_accumulates_on_replay() {
    let mut scene = Scene::default();
    let mut ink = quad();
    ink.border_color = gpui::white();
    scene.insert_primitive(ink);
    scene.push_layer();
    scene.push_vertical_fade(bounds(0., 0., 200., 200.), |t| t);
    scene.push_transformed_layer(Some(transform(1., 0., 50.)));
    scene.insert_primitive(ink);
    scene.pop_layer();
    scene.pop_vertical_fade();
    scene.pop_layer();
    scene.insert_primitive(ink);
    scene.finish();
    for _ in 0..3 {
        let alphas: Vec<_> = scene.quads.iter().map(|q| q.border_color.a).collect();
        assert_eq!(alphas, [1., 0.5, 1.]);
        let mut replayed = Scene::default();
        replayed.replay(0..scene.len(), &scene);
        replayed.finish();
        scene = replayed;
    }
}

#[test]
fn transformed_scene_preserves_ancestor_clip_and_raw_replay() {
    let mut first = Scene::default();
    first.push_transformed_layer(Some(transform(0.5, 10., 20.)));
    let start = first.len();
    first.insert_primitive(quad());
    let end = first.len();
    first.pop_layer();
    first.finish();
    assert_eq!(first.quads[0].bounds, bounds(20., 35., 50., 20.));
    assert_eq!(
        first.quads[0].content_mask.bounds,
        bounds(0., 0., 200., 200.)
    );
    assert_eq!(first.quads[0].border_widths.top, ScaledPixels(1.));
    assert_eq!(first.quads[0].corner_radii.top_left, ScaledPixels(5.));
    let mut second = Scene::default();
    second.push_transformed_layer(Some(transform(0.8, 0., 0.)));
    second.replay(start..end, &first);
    second.pop_layer();
    second.finish();
    assert_eq!(second.quads[0].bounds, bounds(16., 24., 80., 32.));
}
#[test]
fn nested_layers_transform_once_and_untransformed_sibling_stays_put() {
    let mut scene = Scene::default();
    scene.push_transformed_layer(Some(transform(0.5, 10., 20.)));
    scene.push_transformed_layer(Some(transform(0.5, 4., 6.)));
    scene.insert_primitive(quad());
    scene.pop_layer();
    scene.pop_layer();
    scene.insert_primitive(quad());
    scene.finish();
    assert_eq!(scene.quads[0].bounds, bounds(17., 30.5, 25., 10.));
    assert_eq!(scene.quads[1].bounds, quad().bounds);
    // Same-kind quads can share a batch; insertion order still puts the sibling last.
    assert!(scene.quads[0].order <= scene.quads[1].order);
}

#[cfg(windows)]
fn cover() -> gpui::PaintSurface {
    gpui::PaintSurface {
        order: 0,
        bounds: quad().bounds,
        content_mask: quad().content_mask,
        corner_radii: Default::default(),
        source: gpui::WindowsSurfaceSource::Empty,
    }
}

#[cfg(windows)]
#[test]
fn transformed_cover_keeps_badge_above_surface_across_nested_scopes_and_replay() {
    let mut scene = Scene::default();
    scene.push_transformed_layer(Some(transform(0.9, 3., 4.)));
    scene.insert_primitive(quad());
    scene.push_transformed_layer(Some(transform(1., 0., 0.)));
    scene.insert_primitive(cover());
    scene.pop_layer();
    scene.insert_primitive(quad());
    scene.pop_layer();
    scene.finish();
    assert!(scene.quads[0].order <= scene.surfaces[0].order);
    assert!(
        scene.surfaces[0].order < scene.quads[1].order,
        "a later badge cannot be sorted beneath its GPU cover"
    );
    let mut replayed = Scene::default();
    replayed.replay(0..scene.len(), &scene);
    replayed.finish();
    assert!(replayed.surfaces[0].order < replayed.quads[1].order);
    assert_eq!(replayed.surfaces[0].bounds, scene.surfaces[0].bounds);
}

#[cfg(windows)]
#[test]
fn transform_inside_explicit_batch_keeps_child_order_and_original_batch_contract() {
    let mut scene = Scene::default();
    scene.push_layer();
    scene.insert_primitive(quad());
    scene.push_transformed_layer(Some(transform(1., 0., 0.)));
    scene.insert_primitive(cover());
    scene.insert_primitive(quad());
    scene.pop_layer();
    let mut later_batch_primitive = quad();
    later_batch_primitive.bounds = bounds(150., 150., 10., 10.);
    scene.insert_primitive(later_batch_primitive);
    scene.pop_layer();
    scene.finish();
    // Explicit parent batch geometry shares one order; its child is above it.
    assert_eq!(scene.quads[0].order, scene.quads[1].order);
    assert!(scene.surfaces[0].order < scene.quads[2].order);
    assert_eq!(scene.quads[2].bounds, quad().bounds);
}
