//! CSS background planes painted under a scoped component's existing content.
//! The native image decoder and GPU backdrop pass are shared with Appearance.
use crate::native_style_paint::{StyleMetrics, color, definite};
use gpui::{prelude::*, *};
use twilight_theme::native_style::{
    BackgroundAttachment, BackgroundImage, BackgroundLayer, BackgroundRepeat, BackgroundSize,
    GradientDirection, Length,
};
#[path = "native_style_conic.rs"]
mod conic;

/// Accept one CSS url() value already parsed/serialized by Lightning CSS.
pub fn image_url(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("url(")?.strip_suffix(')')?.trim();
    let inner = if inner.len() >= 2
        && (inner.starts_with('"') && inner.ends_with('"')
            || inner.starts_with('\'') && inner.ends_with('\''))
    {
        &inner[1..inner.len() - 1]
    } else {
        inner
    };
    (!inner.is_empty()).then_some(inner)
}

/// Source-defined linear image layer. Keep the underlying card color in `.bg()`
/// so author edits to either CSS longhand remain independent.
pub fn linear_gradient_layer(angle: f32, start: Hsla, end: Hsla) -> BackgroundLayer {
    let stop = |value: Hsla, percent| {
        let c = value.to_rgb();
        let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        twilight_theme::native_style::GradientStop {
            color: twilight_theme::native_style::Color::Rgba([
                byte(c.r),
                byte(c.g),
                byte(c.b),
                byte(c.a),
            ]),
            position: Some(Length::Percent(percent)),
        }
    };
    BackgroundLayer {
        image: BackgroundImage::Linear {
            direction: GradientDirection::Degrees(angle),
            stops: vec![stop(start, 0.), stop(end, 100.)],
        },
        size: BackgroundSize::Explicit([Length::Auto; 2]),
        position: [Length::Percent(0.); 2],
        repeat: [BackgroundRepeat::Repeat; 2],
        attachment: BackgroundAttachment::Scroll,
    }
}

fn needs_gradient_raster(
    direction: GradientDirection,
    stops: &[twilight_theme::native_style::GradientStop],
) -> bool {
    // GPUI's quad gradient uses straight alpha and a different diagonal span.
    // SVG uses CSS's premultiplied colors and exact endpoint geometry.
    stops.len() != 2
        || !matches!(direction, GradientDirection::Degrees(a) if a.rem_euclid(90.).abs() < 0.0001)
        || stops.iter().any(|s| matches!(s.color, twilight_theme::native_style::Color::Rgba([_, _, _, a]) if a != 255))
}

pub struct SurfaceSpec {
    pub background: Option<Fill>,
    pub radii: gpui::CornersRefinement<AbsoluteLength>,
    pub border_widths: Edges<Pixels>,
    pub layers: Vec<BackgroundLayer>,
    pub metrics: StyleMetrics,
    pub blur: f32,
    pub saturation: f32,
    pub opacity: Option<f32>,
    /// CSS transforms make fixed backgrounds paint in the element's box.
    pub fixed_to_element: bool,
}

/// Render a CSS background value in a parameter preview using the production
/// painter, including URLs, layered images and every linear-gradient color stop.
pub fn css_background(value: &str, window: &Window, cx: &App) -> Option<AnyElement> {
    let patch = twilight_theme::native_style::StylePatch::background(value)?;
    if !crate::native_style_paint::unsupported_paint(&patch).is_empty() {
        return None;
    }
    let text = window.text_style();
    let metrics = StyleMetrics {
        viewport: [
            window.viewport_size().width.as_f32(),
            window.viewport_size().height.as_f32(),
        ],
        font_px: text.font_size.to_pixels(window.rem_size()).as_f32(),
        root_font_px: window.rem_size().as_f32(),
        current_color: text.color,
    };
    Some(plane(
        SurfaceSpec {
            background: patch
                .background
                .map(|v| color(v, metrics.current_color).into()),
            radii: Default::default(),
            border_widths: Edges::default(),
            layers: patch.background_layers.unwrap_or_default(),
            metrics,
            blur: 0.,
            saturation: 1.,
            opacity: None,
            fixed_to_element: false,
        },
        window,
        cx,
    ))
}

pub fn plane(spec: SurfaceSpec, window: &Window, cx: &App) -> AnyElement {
    let mut root = div().relative().size_full().overflow_hidden();
    root.style().corner_radii = spec.radii.clone();
    if let Some(opacity) = spec.opacity {
        root = root.opacity(opacity);
    }
    if spec.blur > 0. || (spec.saturation - 1.).abs() > f32::EPSILON {
        let radius = spec
            .radii
            .top_left
            .unwrap_or(px(0.).into())
            .to_pixels(window.rem_size());
        root = root.child(
            crate::BackdropBlur::new("native-css-backdrop", px(spec.blur))
                .rounded_filter(radius, spec.saturation),
        );
    }
    if let Some(background) = spec.background {
        let mut fill = div().absolute().inset_0().size_full();
        fill.style().background = Some(background);
        fill.style().corner_radii = spec.radii.clone();
        root = root.child(fill);
    }
    let radii = Corners {
        top_left: spec
            .radii
            .top_left
            .unwrap_or(px(0.).into())
            .to_pixels(window.rem_size()),
        top_right: spec
            .radii
            .top_right
            .unwrap_or(px(0.).into())
            .to_pixels(window.rem_size()),
        bottom_left: spec
            .radii
            .bottom_left
            .unwrap_or(px(0.).into())
            .to_pixels(window.rem_size()),
        bottom_right: spec
            .radii
            .bottom_right
            .unwrap_or(px(0.).into())
            .to_pixels(window.rem_size()),
    };
    // CSS puts the first image on top; the solid color is always below every image.
    for layer in spec.layers.into_iter().rev() {
        let source = match &layer.image {
            BackgroundImage::Url(url) => {
                let url = crate::ActiveThemeState::for_window(window, cx)
                    .and_then(|t| t.native_asset_url(url))
                    .unwrap_or_else(|| url.clone());
                Some(crate::resolve_image_source(&url))
            }
            _ => None,
        };
        let metrics = spec.metrics;
        let prepared_layer = layer.clone();
        root = root.child(
            canvas(
                move |bounds, window, cx| {
                    let image = source
                        .as_ref()
                        .and_then(|s| s.use_data(None, window, cx))
                        .and_then(Result::ok);
                    let raster = match &prepared_layer.image {
                        BackgroundImage::Linear { direction, stops } => {
                            needs_gradient_raster(*direction, stops)
                        }
                        BackgroundImage::Radial { .. } => true,
                        _ => false,
                    };
                    // All raster-backed gradients share the same attachment, DPR,
                    // tile size and clipping as the existing image layer.
                    let area = positioning_area(
                        bounds,
                        spec.border_widths,
                        prepared_layer.attachment,
                        spec.fixed_to_element,
                        window.viewport_size(),
                    ).size;
                    if area.width <= px(0.) || area.height <= px(0.) {
                        return (image, None);
                    }
                    let tile =
                        || tile_size(&prepared_layer, area, area, metrics, window.rem_size());
                    let gradient = if let BackgroundImage::Interpolated {
                        shape,
                        method,
                        colors,
                        hints,
                        repeating,
                    } = &prepared_layer.image
                    {
                        conic::explicit_texture(
                            tile(),
                            shape,
                            *method,
                            colors,
                            hints,
                            *repeating,
                            metrics,
                            window,
                            cx,
                        )
                    } else if let BackgroundImage::Conic {
                        from_turns,
                        center,
                        stops,
                        repeating,
                        perceptual,
                    } = &prepared_layer.image
                    {
                        conic::texture(
                            tile(),
                            *center,
                            *from_turns,
                            stops,
                            *repeating,
                            *perceptual,
                            metrics,
                            window,
                            cx,
                        )
                    } else if raster {
                        let tile = tile();
                        if tile.width <= px(0.) || tile.height <= px(0.) {
                            return (image, None);
                        }
                        let svg = match &prepared_layer.image {
                            BackgroundImage::Linear { direction, stops } => gradient_svg(
                                *direction,
                                stops,
                                tile.width.as_f32(),
                                tile.height.as_f32(),
                                metrics,
                                window.scale_factor(),
                            ),
                            BackgroundImage::Radial {
                                circle,
                                size,
                                center,
                                stops,
                                repeating,
                            } => radial_svg(
                                *circle,
                                *size,
                                *center,
                                stops,
                                *repeating,
                                tile.width.as_f32(),
                                tile.height.as_f32(),
                                metrics,
                                window.scale_factor(),
                            ),
                            _ => unreachable!(),
                        };
                        // Resizing generates a distinct SVG on each frame. These tiles must
                        // age out with the other gradients, not live in the generic image cache.
                        conic::svg_texture(tile, svg, window, cx)
                    } else {
                        None
                    };
                    (image, gradient)
                },
                move |bounds, (image, gradient), window, _| {
                    let area = positioning_area(
                        bounds,
                        spec.border_widths,
                        layer.attachment,
                        spec.fixed_to_element,
                        window.viewport_size(),
                    );
                    if area.size.width <= px(0.) || area.size.height <= px(0.) {
                        return;
                    }
                    let natural = image
                        .as_ref()
                        .filter(|image| image.frame_count() > 0)
                        .map(|image| image.render_size(0))
                        .unwrap_or(area.size);
                    if matches!(layer.image, BackgroundImage::Url(_)) && image.is_none() {
                        return;
                    }
                    let tile_size =
                        tile_size(&layer, area.size, natural, metrics, window.rem_size());
                    if tile_size.width <= px(0.) || tile_size.height <= px(0.) {
                        return;
                    }
                    let offset = point(
                        resolve(
                            layer.position[0],
                            (area.size.width - tile_size.width).as_f32(),
                            metrics,
                        ),
                        resolve(
                            layer.position[1],
                            (area.size.height - tile_size.height).as_f32(),
                            metrics,
                        ),
                    );
                    let xs = axis_tiles(
                        area.origin.x.as_f32(),
                        area.size.width.as_f32(),
                        tile_size.width.as_f32(),
                        offset.x,
                        layer.repeat[0],
                        bounds.left().as_f32(),
                        bounds.right().as_f32(),
                    );
                    let ys = axis_tiles(
                        area.origin.y.as_f32(),
                        area.size.height.as_f32(),
                        tile_size.height.as_f32(),
                        offset.y,
                        layer.repeat[1],
                        bounds.top().as_f32(),
                        bounds.bottom().as_f32(),
                    );
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        for &(x, w) in &xs {
                            for &(y, h) in &ys {
                                let tile = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
                                if let Some(image) =
                                    image.as_ref().filter(|image| image.frame_count() > 0)
                                {
                                    if let Err(error) = window.paint_image_subpixel(
                                        bounds,
                                        tile,
                                        radii,
                                        image.clone(),
                                        0,
                                        false,
                                    ) {
                                        tracing::warn!("CSS background image: {error}");
                                    }
                                } else if let Some(gradient) = &gradient {
                                    if let Err(error) = window.paint_image_subpixel(
                                        bounds,
                                        tile,
                                        radii,
                                        gradient.clone(),
                                        0,
                                        false,
                                    ) {
                                        tracing::warn!("CSS background gradient: {error}");
                                    }
                                } else if let BackgroundImage::Linear { direction, stops } =
                                    &layer.image
                                {
                                    if stops.len() != 2 {
                                        continue;
                                    }
                                    let angle = gradient_angle(*direction, w, h);
                                    let rad = angle.to_radians();
                                    let line = (w * rad.sin().abs() + h * rad.cos().abs())
                                        .max(f32::EPSILON);
                                    let stop = |i: usize, default| {
                                        linear_color_stop(
                                            color(stops[i].color, metrics.current_color),
                                            stops[i]
                                                .position
                                                .map(|p| resolve(p, line, metrics) / line)
                                                .unwrap_or(default),
                                        )
                                    };
                                    let mut quad = fill(
                                        tile,
                                        linear_gradient(angle, stop(0, 0.), stop(1, 1.)),
                                    );
                                    if tile == bounds {
                                        quad.corner_radii = radii;
                                    }
                                    window.paint_quad(quad);
                                }
                            }
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
    }
    root.into_any_element()
}

fn positioning_area(
    bounds: Bounds<Pixels>,
    border: Edges<Pixels>,
    attachment: BackgroundAttachment,
    fixed_to_element: bool,
    viewport: Size<Pixels>,
) -> Bounds<Pixels> {
    if attachment == BackgroundAttachment::Fixed && !fixed_to_element {
        return Bounds::new(point(px(0.), px(0.)), viewport);
    }
    // CSS's default image origin is the padding box. Its clipping area and
    // solid color still cover the border box, including transparent borders.
    Bounds::new(
        bounds.origin + point(border.left, border.top),
        size(
            (bounds.size.width - border.left - border.right).max(px(0.)),
            (bounds.size.height - border.top - border.bottom).max(px(0.)),
        ),
    )
}

fn gradient_angle(direction: GradientDirection, w: f32, h: f32) -> f32 {
    match direction {
        GradientDirection::Degrees(angle) => angle,
        GradientDirection::Corner { right, bottom } => {
            let a = h.atan2(w).to_degrees();
            match (right, bottom) {
                (true, false) => a,
                (true, true) => 180. - a,
                (false, true) => 180. + a,
                (false, false) => 360. - a,
            }
        }
    }
}

fn radial_geometry(
    circle: bool,
    size: twilight_theme::native_style::RadialSize,
    center: [twilight_theme::native_style::GradientPosition; 2],
    w: f32,
    h: f32,
    metrics: StyleMetrics,
) -> (f32, f32, f32, f32) {
    use twilight_theme::native_style::{RadialExtent as E, RadialSize as S};
    let at = |position: twilight_theme::native_style::GradientPosition, base| {
        let offset = resolve(position.value, base, metrics);
        if position.from_end {
            base - offset
        } else {
            offset
        }
    };
    let x = at(center[0], w);
    let y = at(center[1], h);
    let dx = [x.abs(), (w - x).abs()];
    let dy = [y.abs(), (h - y).abs()];
    let radii = match size {
        S::Explicit([rx, ry]) => [resolve(rx, w, metrics), resolve(ry, h, metrics)],
        S::Extent(extent) => {
            let closest = matches!(extent, E::ClosestSide | E::ClosestCorner);
            let axis = |v: [f32; 2]| {
                if closest {
                    v[0].min(v[1])
                } else {
                    v[0].max(v[1])
                }
            };
            let sx = axis(dx);
            let sy = axis(dy);
            if circle {
                let r = if matches!(extent, E::ClosestCorner | E::FarthestCorner) {
                    sx.hypot(sy)
                } else if closest {
                    sx.min(sy)
                } else {
                    sx.max(sy)
                };
                [r, r]
            } else if matches!(extent, E::ClosestCorner | E::FarthestCorner) {
                [sx * std::f32::consts::SQRT_2, sy * std::f32::consts::SQRT_2]
            } else {
                [sx, sy]
            }
        }
    };
    (x, y, radii[0].max(f32::EPSILON), radii[1].max(f32::EPSILON))
}

fn radial_svg(
    circle: bool,
    size: twilight_theme::native_style::RadialSize,
    center: [twilight_theme::native_style::GradientPosition; 2],
    stops: &[twilight_theme::native_style::GradientStop],
    repeating: bool,
    w: f32,
    h: f32,
    metrics: StyleMetrics,
    scale: f32,
) -> String {
    let (x, y, rx, ry) = radial_geometry(circle, size, center, w, h, metrics);
    let positions = stop_positions(stops, rx, metrics);
    let colors = premultiplied_stops(stops, &positions, metrics);
    let reach = [x, x - w]
        .into_iter()
        .flat_map(|dx| [y, y - h].map(|dy| (dx / rx).hypot(dy / ry)))
        .fold(1.0_f32, f32::max);
    let period = positions.last().copied().unwrap_or(1.) - positions.first().copied().unwrap_or(0.);
    let mut samples = Vec::new();
    if repeating && period > f32::EPSILON {
        let first = positions.first().copied().unwrap_or(0.);
        let from = (-first / period).floor() as i32 - 1;
        let to = ((reach - first) / period).ceil() as i32;
        for cycle in from..=to {
            samples.extend(colors.iter().map(|(c, p)| (*c, *p + cycle as f32 * period)));
        }
    } else if repeating {
        if let Some((color, _)) = colors.last() {
            samples.extend([(*color, 0.), (*color, reach)]);
        }
    } else {
        samples = colors;
    }
    // SVG disallows negative radial offsets. Compute the boundary color before
    // dropping negative stops, preserving CSS interpolation across the center.
    if let Some(i) = samples.iter().position(|(_, p)| *p >= 0.) {
        if i > 0 && samples[i].1 > 0. {
            let (a, pa) = samples[i - 1];
            let (b, pb) = samples[i];
            let t = -pa / (pb - pa);
            let alpha = a.a * (1. - t) + b.a * t;
            let channel = |a: f32, b: f32| {
                if alpha > 0. {
                    (a * samples[i - 1].0.a * (1. - t) + b * samples[i].0.a * t) / alpha
                } else {
                    0.
                }
            };
            samples[i - 1] = (
                Rgba {
                    r: channel(a.r, b.r),
                    g: channel(a.g, b.g),
                    b: channel(a.b, b.b),
                    a: alpha,
                },
                0.,
            );
            samples.drain(..i - 1);
        } else {
            samples.drain(..i);
        }
    }
    let radius = samples
        .last()
        .map(|(_, p)| *p)
        .unwrap_or(1.)
        .max(reach)
        .max(f32::EPSILON);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {w} {h}"><defs><radialGradient id="g" gradientUnits="userSpaceOnUse" color-interpolation="sRGB" cx="0" cy="0" r="{}" gradientTransform="translate({x} {y}) scale(1 {})">"#,
        (w * scale).ceil().max(1.),
        (h * scale).ceil().max(1.),
        rx * radius,
        ry / rx
    );
    for (c, p) in samples {
        svg.push_str(&format!(
            r#"<stop offset="{}" stop-color="rgb({},{},{})" stop-opacity="{}"/>"#,
            (p / radius).clamp(0., 1.),
            c.r * 255.,
            c.g * 255.,
            c.b * 255.,
            c.a
        ));
    }
    svg.push_str(
        r##"</radialGradient></defs><rect width="100%" height="100%" fill="url(#g)"/></svg>"##,
    );
    svg
}

fn stop_positions(
    stops: &[twilight_theme::native_style::GradientStop],
    line: f32,
    metrics: StyleMetrics,
) -> Vec<f32> {
    fix_positions(
        stops
            .iter()
            .map(|s| s.position.map(|p| resolve(p, line, metrics) / line))
            .collect(),
    )
}

fn fix_positions(mut positions: Vec<Option<f32>>) -> Vec<f32> {
    if positions.is_empty() {
        return Vec::new();
    }
    if positions[0].is_none() {
        positions[0] = Some(0.);
    }
    let last = positions.len() - 1;
    if positions[last].is_none() {
        positions[last] = Some(1.);
    }
    let mut previous = f32::NEG_INFINITY;
    for value in positions.iter_mut().flatten() {
        *value = value.max(previous);
        previous = *value;
    }
    let mut start = 0;
    while start < last {
        let end = (start + 1..=last)
            .find(|i| positions[*i].is_some())
            .expect("last stop is fixed");
        let a = positions[start].unwrap();
        let b = positions[end].unwrap();
        for (i, position) in positions.iter_mut().enumerate().take(end).skip(start + 1) {
            *position = Some(a + (b - a) * (i - start) as f32 / (end - start) as f32);
        }
        start = end;
    }
    positions.into_iter().map(Option::unwrap).collect()
}

fn gradient_svg(
    direction: GradientDirection,
    stops: &[twilight_theme::native_style::GradientStop],
    w: f32,
    h: f32,
    metrics: StyleMetrics,
    scale: f32,
) -> String {
    let angle = gradient_angle(direction, w, h).to_radians();
    let dx = angle.sin();
    let dy = -angle.cos();
    let line = (w * dx.abs() + h * dy.abs()).max(f32::EPSILON);
    let positions = stop_positions(stops, line, metrics);
    let first = positions.first().copied().unwrap_or(0.).min(0.);
    let last = positions.last().copied().unwrap_or(1.).max(1.);
    let span = (last - first).max(f32::EPSILON);
    let x1 = w / 2. + dx * line * (first - 0.5);
    let y1 = h / 2. + dy * line * (first - 0.5);
    let x2 = w / 2. + dx * line * (last - 0.5);
    let y2 = h / 2. + dy * line * (last - 0.5);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {w} {h}"><defs><linearGradient id="g" gradientUnits="userSpaceOnUse" color-interpolation="sRGB" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">"#,
        (w * scale).max(1.).ceil(),
        (h * scale).max(1.).ceil()
    );
    for (rgba, position) in premultiplied_stops(stops, &positions, metrics) {
        svg.push_str(&format!(
            r#"<stop offset="{}" stop-color="rgb({},{},{})" stop-opacity="{}"/>"#,
            (position - first) / span,
            rgba.r * 255.,
            rgba.g * 255.,
            rgba.b * 255.,
            rgba.a
        ));
    }
    svg.push_str(
        r##"</linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/></svg>"##,
    );
    svg
}

fn premultiplied_stops(
    stops: &[twilight_theme::native_style::GradientStop],
    positions: &[f32],
    metrics: StyleMetrics,
) -> Vec<(Rgba, f32)> {
    let colors: Vec<Rgba> = stops
        .iter()
        .map(|s| color(s.color, metrics.current_color).into())
        .collect();
    let mut result = Vec::new();
    for i in 0..colors.len().saturating_sub(1) {
        let mut a = colors[i];
        let mut b = colors[i + 1];
        // SVG 1.1 interpolates straight RGB; CSS gradients interpolate the
        // premultiplied colors. A zero-alpha endpoint inherits its neighbor's
        // RGB exactly. For two visible unequal alphas, sample the rational
        // straight-color curve while alpha and position remain linear.
        if a.a == 0. {
            a.r = b.r;
            a.g = b.g;
            a.b = b.b;
        }
        if b.a == 0. {
            b.r = a.r;
            b.g = a.g;
            b.b = a.b;
        }
        let steps = if a.a > 0. && b.a > 0. && (a.a - b.a).abs() > f32::EPSILON {
            64
        } else {
            1
        };
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let alpha = a.a * (1. - t) + b.a * t;
            let mix = |x: f32, y: f32| {
                if alpha > 0. {
                    (x * a.a * (1. - t) + y * b.a * t) / alpha
                } else {
                    x
                }
            };
            result.push((
                Rgba {
                    r: mix(a.r, b.r),
                    g: mix(a.g, b.g),
                    b: mix(a.b, b.b),
                    a: alpha,
                },
                positions[i] * (1. - t) + positions[i + 1] * t,
            ));
        }
    }
    result
}

fn resolve(value: Length, base: f32, metrics: StyleMetrics) -> f32 {
    definite(value, metrics)
        .map(|v| {
            v.to_pixels(px(base).into(), px(metrics.root_font_px))
                .as_f32()
        })
        .unwrap_or(0.)
}

fn tile_size(
    layer: &BackgroundLayer,
    area: Size<Pixels>,
    natural: Size<Pixels>,
    metrics: StyleMetrics,
    rem: Pixels,
) -> Size<Pixels> {
    let mut tile = match layer.size {
        BackgroundSize::Cover | BackgroundSize::Contain => {
            let scale = if layer.size == BackgroundSize::Cover {
                (area.width / natural.width).max(area.height / natural.height)
            } else {
                (area.width / natural.width).min(area.height / natural.height)
            };
            size(natural.width * scale, natural.height * scale)
        }
        BackgroundSize::Explicit([width, height]) => {
            let w = definite(width, metrics).map(|v| v.to_pixels(area.width.into(), rem));
            let h = definite(height, metrics).map(|v| v.to_pixels(area.height.into(), rem));
            match (w, h) {
                (Some(w), Some(h)) => size(w, h),
                (Some(w), None) => size(w, natural.height * (w / natural.width)),
                (None, Some(h)) => size(natural.width * (h / natural.height), h),
                (None, None) => natural,
            }
        }
    };
    let round = |area: Pixels, n: Pixels| {
        if n > px(0.) {
            area / (area / n).round().max(1.)
        } else {
            n
        }
    };
    if layer.repeat[0] == BackgroundRepeat::Round {
        tile.width = round(area.width, tile.width);
    }
    if layer.repeat[1] == BackgroundRepeat::Round {
        tile.height = round(area.height, tile.height);
    }
    // An auto axis keeps the intrinsic ratio when the opposite axis is rounded.
    if let BackgroundSize::Explicit([width, height]) = layer.size {
        if height == Length::Auto
            && layer.repeat[0] == BackgroundRepeat::Round
            && layer.repeat[1] != BackgroundRepeat::Round
        {
            tile.height = natural.height * (tile.width / natural.width);
        }
        if width == Length::Auto
            && layer.repeat[1] == BackgroundRepeat::Round
            && layer.repeat[0] != BackgroundRepeat::Round
        {
            tile.width = natural.width * (tile.height / natural.height);
        }
    }
    tile
}

fn axis_tiles(
    origin: f32,
    area: f32,
    tile: f32,
    offset: f32,
    repeat: BackgroundRepeat,
    clip_start: f32,
    clip_end: f32,
) -> Vec<(f32, f32)> {
    // Chromium's non-repeating background moves the destination rectangle to
    // a rounded positive offset. Repetition instead preserves its continuous
    // phase, and a negative offset remains an image-space crop in either mode.
    let no_repeat = || {
        let start = origin + offset;
        vec![(if offset > 0. { start.round() } else { start }, tile)]
    };
    if repeat == BackgroundRepeat::NoRepeat {
        return no_repeat();
    }
    if repeat == BackgroundRepeat::Space {
        let count = (area / tile).floor() as usize;
        if count < 2 {
            return no_repeat();
        }
        let stride = (area - tile) / (count - 1) as f32;
        return (0..count)
            .map(|i| (origin + i as f32 * stride, tile))
            .collect();
    }
    let first = origin + offset;
    let start = ((clip_start - first) / tile).floor() as i32;
    let end = ((clip_end - first) / tile).ceil() as i32;
    (start..end)
        .map(|i| (first + i as f32 * tile, tile))
        .collect()
}

#[cfg(test)]
mod tests {
    #[core::prelude::v1::test]
    fn background_images_use_padding_box_geometry_but_keep_border_box_tiles() {
        let bounds = Bounds::new(point(px(983.), px(0.)), size(px(46.), px(40.)));
        let area = positioning_area(
            bounds,
            Edges::all(px(2.)),
            BackgroundAttachment::Scroll,
            false,
            size(px(1180.), px(727.)),
        );
        assert_eq!(area, Bounds::new(point(px(985.), px(2.)), size(px(42.), px(36.))));
        let layer = linear_gradient_layer(90., rgb(0xff0000).into(), rgb(0x0000ff).into());
        assert_eq!(tile_size(&layer, area.size, area.size, metrics(), px(16.)), area.size);
        // Default repeat continues under the border; origin must not be
        // implemented by cropping the complete paint plane to the padding box.
        assert_eq!(
            axis_tiles(985., 42., 42., 0., BackgroundRepeat::Repeat, 983., 1029.),
            vec![(943., 42.), (985., 42.), (1027., 42.)],
        );
        assert_eq!(
            axis_tiles(985., 42., 42., 0., BackgroundRepeat::NoRepeat, 983., 1029.),
            vec![(985., 42.)],
        );
    }
    #[core::prelude::v1::test]
    fn background_origin_keeps_fixed_viewports_and_individual_border_edges() {
        let bounds = Bounds::new(point(px(30.), px(50.)), size(px(100.), px(60.)));
        let border = Edges { top: px(1.), right: px(3.), bottom: px(5.), left: px(7.) };
        let viewport = size(px(1180.), px(727.));
        assert_eq!(
            positioning_area(bounds, border, BackgroundAttachment::Fixed, false, viewport),
            Bounds::new(point(px(0.), px(0.)), viewport),
        );
        for attachment in [BackgroundAttachment::Scroll, BackgroundAttachment::Fixed] {
            assert_eq!(
                positioning_area(bounds, border, attachment, true, viewport),
                Bounds::new(point(px(37.), px(51.)), size(px(90.), px(54.))),
            );
        }
        assert_eq!(
            positioning_area(bounds, Edges::default(), BackgroundAttachment::Scroll, false, viewport),
            bounds,
        );
    }
    #[core::prelude::v1::test]
    fn radial_sizes_and_repeated_stops_follow_css_box_geometry() {
        use twilight_theme::native_style::{
            GradientPosition, RadialExtent, RadialSize, StylePatch,
        };
        let metrics = StyleMetrics {
            viewport: [1180., 760.],
            font_px: 14.,
            root_font_px: 14.,
            current_color: Hsla::white(),
        };
        let center = [GradientPosition {
            value: Length::Percent(50.),
            from_end: false,
        }; 2];
        let (_, _, rx, ry) = radial_geometry(
            false,
            RadialSize::Extent(RadialExtent::FarthestCorner),
            center,
            200.,
            100.,
            metrics,
        );
        assert!((rx - 100. * std::f32::consts::SQRT_2).abs() < 0.001);
        assert!((ry - 50. * std::f32::consts::SQRT_2).abs() < 0.001);
        let patch = StylePatch::background(
            "repeating-radial-gradient(circle, #18202a 0px 3px, #364552 4px 5px)",
        )
        .unwrap();
        let BackgroundImage::Radial {
            circle,
            size,
            center,
            stops,
            repeating,
        } = &patch.background_layers.unwrap()[0].image
        else {
            panic!("radial")
        };
        let svg = radial_svg(
            *circle, *size, *center, stops, *repeating, 190., 190., metrics, 1.,
        );
        assert!(svg.contains("radialGradient"));
        assert!(
            svg.matches("<stop ").count() > 100,
            "all vinyl rings must be painted"
        );
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
    }
    use super::*;
    #[core::prelude::v1::test]
    fn url_values_keep_data_payload_and_local_paths() {
        assert_eq!(
            image_url("url(\"data:image/png;base64,aBC=\")"),
            Some("data:image/png;base64,aBC=")
        );
        assert_eq!(
            image_url("url('theme-asset://asset/theme/images/paper.png')"),
            Some("theme-asset://asset/theme/images/paper.png")
        );
        assert_eq!(image_url("none"), None);
    }
    fn metrics() -> StyleMetrics {
        StyleMetrics {
            viewport: [1000., 800.],
            font_px: 14.,
            root_font_px: 16.,
            current_color: Hsla::black(),
        }
    }
    #[core::prelude::v1::test]
    fn image_contain_repeat_and_single_axis_sizes_follow_css_geometry() {
        let patch =
            twilight_theme::native_style::StylePatch::background("url('x') center / contain")
                .unwrap();
        let mut layer = patch.background_layers.unwrap().remove(0);
        assert_eq!(
            tile_size(
                &layer,
                size(px(300.), px(200.)),
                size(px(160.), px(80.)),
                metrics(),
                px(16.)
            ),
            size(px(300.), px(150.))
        );
        assert_eq!(
            axis_tiles(0., 200., 150., 25., BackgroundRepeat::Repeat, 0., 200.),
            vec![(-125., 150.), (25., 150.), (175., 150.)]
        );
        assert_eq!(
            axis_tiles(0., 200., 150., 25., BackgroundRepeat::NoRepeat, 0., 200.),
            vec![(25., 150.)]
        );
        layer.size = BackgroundSize::Explicit([Length::Auto, Length::Percent(100.)]);
        assert_eq!(
            tile_size(
                &layer,
                size(px(300.), px(200.)),
                size(px(160.), px(80.)),
                metrics(),
                px(16.)
            ),
            size(px(400.), px(200.))
        );
    }
    #[core::prelude::v1::test]
    fn fractional_repeat_phase_and_no_repeat_destination_match_browser_raster() {
        assert_eq!(
            axis_tiles(0., 723., 628., 47.5, BackgroundRepeat::Repeat, 0., 723.),
            vec![(-580.5, 628.), (47.5, 628.), (675.5, 628.)]
        );
        assert_eq!(
            axis_tiles(0., 723., 628., 47.5, BackgroundRepeat::NoRepeat, 0., 723.),
            vec![(48., 628.)]
        );
        assert_eq!(
            axis_tiles(0., 723., 628., 47.5, BackgroundRepeat::Space, 0., 723.),
            vec![(48., 628.)]
        );
        assert_eq!(
            axis_tiles(0., 723., 800., -38.5, BackgroundRepeat::NoRepeat, 0., 723.),
            vec![(-38.5, 800.)]
        );
    }
    #[core::prelude::v1::test]
    fn native_multi_stop_raster_retains_middle_colors_and_stop_intervals() {
        let patch = twilight_theme::native_style::StylePatch::background(
            "linear-gradient(90deg,#ff0000 0%,#00ff00 20%,#0000ff 80%,#ffffff 100%)",
        )
        .unwrap();
        let layer = &patch.background_layers.unwrap()[0];
        let BackgroundImage::Linear { direction, stops } = &layer.image else {
            panic!("linear gradient expected")
        };
        let svg = gradient_svg(*direction, stops, 200., 40., metrics(), 1.);
        let image = conic::render_svg(&SvgRenderer::new(std::sync::Arc::new(())), &svg, [200, 40])
            .unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let width = image.size(0).width.0 as usize;
        let height = image.size(0).height.0 as usize;
        let pixel = |x: usize| {
            let index = 4 * ((height / 2) * width + x * width / 200);
            &bytes[index..index + 4]
        };
        // RenderImage uses BGRA; these middle colors cannot be reconstructed by a
        // first/last-only red-to-white gradient.
        assert!(
            pixel(40)[1] > 248 && pixel(40)[0] < 8 && pixel(40)[2] < 8,
            "green stop {:?} in {width}x{height}",
            pixel(40)
        );
        assert!(
            pixel(160)[0] > 248 && pixel(160)[1] < 8 && pixel(160)[2] < 8,
            "blue stop {:?}",
            pixel(160)
        );
        assert!(
            pixel(100)[0] > 120 && pixel(100)[1] > 120 && pixel(100)[2] < 8,
            "midpoint {:?}",
            pixel(100)
        );
    }
    #[core::prelude::v1::test]
    fn omitted_stops_share_only_the_interval_between_explicit_neighbors() {
        let patch = twilight_theme::native_style::StylePatch::background(
            "linear-gradient(red 10%,green,blue 70%,white)",
        )
        .unwrap();
        let BackgroundImage::Linear { stops, .. } = &patch.background_layers.unwrap()[0].image
        else {
            panic!("linear gradient expected")
        };
        let positions = stop_positions(stops, 200., metrics());
        for (actual, expected) in positions.iter().zip([0.1, 0.4, 0.7, 1.]) {
            assert!((actual - expected).abs() < 0.0001);
        }
    }

    #[core::prelude::v1::test]
    fn translucent_gradient_keeps_premultiplied_accent_over_independent_color() {
        let layer = linear_gradient_layer(115., Hsla::transparent_black(), rgb(0x2563eb).into());
        let BackgroundImage::Linear { direction, stops } = layer.image else {
            panic!("linear")
        };
        assert!(needs_gradient_raster(direction, &stops));
        let svg = gradient_svg(direction, &stops, 200., 40., metrics(), 1.);
        let image = conic::render_svg(&SvgRenderer::new(std::sync::Arc::new(())), &svg, [200, 40])
            .unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let width = image.size(0).width.0 as usize;
        let height = image.size(0).height.0 as usize;
        let i = 4 * ((height / 2) * width + width / 2);
        let p = &bytes[i..i + 4];
        // SvgRenderer already unpremultiplies its BGRA output for paint_image.
        // CSS's transparent endpoint must therefore retain the visible accent's
        // straight RGB rather than fade toward black before alpha compositing.
        assert!((110..145).contains(&p[3]), "{p:?}");
        assert!((p[0] as i32 - 235).abs() <= 2, "{p:?}");
        assert!((p[1] as i32 - 99).abs() <= 2, "{p:?}");
        assert!((p[2] as i32 - 37).abs() <= 2, "{p:?}");
    }

    #[core::prelude::v1::test]
    fn unequal_visible_alphas_interpolate_premultiplied_css_colors() {
        let layer =
            linear_gradient_layer(90., rgb(0xff0000).alpha(0.25).into(), rgb(0x0000ff).into());
        let BackgroundImage::Linear { direction, stops } = layer.image else {
            panic!("linear")
        };
        let svg = gradient_svg(direction, &stops, 200., 40., metrics(), 1.);
        let image = conic::render_svg(&SvgRenderer::new(std::sync::Arc::new(())), &svg, [200, 40])
            .unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let width = image.size(0).width.0 as usize;
        let height = image.size(0).height.0 as usize;
        let i = 4 * ((height / 2) * width + width / 2);
        let p = &bytes[i..i + 4];
        // Midpoint: alpha=.625 and straight RGB=(.2,0,.8), not (.5,0,.5).
        assert!((p[0] as i32 - 204).abs() <= 3, "{p:?}");
        assert!(p[1] <= 1, "{p:?}");
        assert!((p[2] as i32 - 51).abs() <= 3, "{p:?}");
        assert!((p[3] as i32 - 159).abs() <= 2, "{p:?}");
    }
}
