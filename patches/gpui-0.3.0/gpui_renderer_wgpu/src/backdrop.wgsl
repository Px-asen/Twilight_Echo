// Effects computed from the pixels below a surface.
//
// This is the source for both portable renderers. gpui_platform_apple/src/backdrop.metal
// is generated from it; see "Backdrop effects" in patches/gpui-0.3.0/README.md.
// The passes and their uniforms are planned in gpui/src/backdrop.rs.

struct Params {
    // The rectangle to draw, in pixels of the target.
    output_rect: vec4<f32>,
    // xy: size of the target. z: source texels per target pixel. w: effect opacity.
    output: vec4<f32>,
    // xy: target pixel at the source's first texel. zw: frame pixel at the capture's.
    origins: vec4<f32>,
    // The first and last texel centres that may be read.
    source_limits: vec4<f32>,
    capture_limits: vec4<f32>,
    // The surface's origin and size in the frame.
    surface: vec4<f32>,
    // Radii clockwise from the top left corner.
    corners: vec4<f32>,
    // xy: blur direction. z: weight of the centre texel. w: saturation.
    filtering: vec4<f32>,
    // Two (offset, weight) pairs each.
    pairs: array<vec4<f32>, 3>,
    // rgb: inward displacement at the rim. w: radius of the lens.
    refraction: vec4<f32>,
    // xy: displacement of the whole panel. zw: direction of the light.
    optics: vec4<f32>,
    // Contrast, brightness, highlight strength, share of the diffused backdrop.
    tone: vec4<f32>,
    tint: vec4<f32>,
    // x: distance between diffusion samples, in source texels.
    diffusion: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var source_texture: texture_2d<f32>;
@group(0) @binding(2) var capture_texture: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;

@vertex
fn vs_backdrop(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    let unit = vec2<f32>(f32(vertex & 1u), f32(vertex >> 1u));
    let position = params.output_rect.xy + unit * params.output_rect.zw;
    let device_position = position / params.output.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return vec4<f32>(device_position, 0.0, 1.0);
}

// Scratch textures can be larger than the part in use, so reads are clamped to
// that part rather than to the texture.
fn read_source(texel: vec2<f32>) -> vec4<f32> {
    let limited = clamp(texel, params.source_limits.xy, params.source_limits.zw);
    let size = vec2<f32>(textureDimensions(source_texture));
    return textureSampleLevel(source_texture, linear_sampler, limited / size, 0.0);
}

fn read_capture(texel: vec2<f32>) -> vec4<f32> {
    let limited = clamp(texel, params.capture_limits.xy, params.capture_limits.zw);
    let size = vec2<f32>(textureDimensions(capture_texture));
    return textureSampleLevel(capture_texture, linear_sampler, limited / size, 0.0);
}

fn untouched(position: vec2<f32>) -> vec4<f32> {
    return textureLoad(capture_texture, vec2<i32>(position - params.origins.zw), 0);
}

fn source_texel(position: vec2<f32>) -> vec2<f32> {
    return (position - params.origins.xy) * params.output.z;
}

fn blurred(position: vec2<f32>) -> vec4<f32> {
    let texel = source_texel(position);
    let center_weight = params.filtering.z;
    var color = read_source(texel);
    // Reductions read exactly between four texels, and the final enlargement is
    // one bilinear read too, so neither needs the kernel.
    if center_weight < 1.0 {
        color *= center_weight;
        for (var index = 0; index < 3; index += 1) {
            let pair = params.pairs[index];
            let near = params.filtering.xy * pair.x;
            let far = params.filtering.xy * pair.z;
            color += (read_source(texel - near) + read_source(texel + near)) * pair.y;
            color += (read_source(texel - far) + read_source(texel + far)) * pair.w;
        }
    }
    return color;
}

@fragment
fn fs_backdrop_blur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return blurred(position.xy);
}

@fragment
fn fs_backdrop_kawase_down(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = source_texel(position.xy);
    let spread = params.diffusion.x;
    let mirrored = vec2<f32>(spread, -spread);
    var sum = read_source(texel) * 4.0;
    sum += read_source(texel - spread);
    sum += read_source(texel + spread);
    sum += read_source(texel + mirrored);
    sum += read_source(texel - mirrored);
    return sum * 0.125;
}

@fragment
fn fs_backdrop_kawase_up(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = source_texel(position.xy);
    let spread = params.diffusion.x;
    let horizontal = vec2<f32>(2.0 * spread, 0.0);
    let vertical = vec2<f32>(0.0, 2.0 * spread);
    let mirrored = vec2<f32>(spread, -spread);
    var sum = read_source(texel - horizontal) + read_source(texel + horizontal);
    sum += read_source(texel - vertical) + read_source(texel + vertical);
    sum += (read_source(texel - spread) + read_source(texel + spread)) * 2.0;
    sum += (read_source(texel - mirrored) + read_source(texel + mirrored)) * 2.0;
    return sum / 12.0;
}

// The target is 8x8 texels that spread evenly over the visible surface.
@fragment
fn fs_backdrop_sample(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let unit = position.xy / params.output.xy;
    return read_source(params.surface.xy + unit * params.surface.zw);
}

struct Edge {
    // Signed distance to the outline, negative inside.
    distance: f32,
    // Outward direction of the nearest point on the outline.
    normal: vec2<f32>,
}

fn surface_edge(position: vec2<f32>) -> Edge {
    let half_size = params.surface.zw * 0.5;
    let point = position - params.surface.xy - half_size;
    let is_left = point.x < 0.0;
    let is_top = point.y < 0.0;
    let left_radius = select(params.corners.w, params.corners.x, is_top);
    let right_radius = select(params.corners.z, params.corners.y, is_top);
    let radius = select(right_radius, left_radius, is_left);
    let outward = vec2<f32>(select(1.0, -1.0, is_left), select(1.0, -1.0, is_top));
    let corner = abs(point) - half_size + radius;

    var edge: Edge;
    edge.distance = min(max(corner.x, corner.y), 0.0)
        + length(max(corner, vec2<f32>(0.0))) - radius;
    if corner.x > 0.0 && corner.y > 0.0 {
        edge.normal = outward * normalize(corner);
    } else if corner.x > corner.y {
        edge.normal = vec2<f32>(outward.x, 0.0);
    } else {
        edge.normal = vec2<f32>(0.0, outward.y);
    }
    return edge;
}

fn edge_coverage(distance: f32) -> f32 {
    return clamp(0.5 - distance, 0.0, 1.0);
}

@fragment
fn fs_backdrop_filter(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let coverage = edge_coverage(surface_edge(position.xy).distance);
    let color = blurred(position.xy);
    let luma = dot(color.rgb, vec3<f32>(0.213, 0.715, 0.072));
    let saturated = mix(vec3<f32>(luma), color.rgb, params.filtering.w);
    let filtered = vec4<f32>(clamp(saturated, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
    return mix(untouched(position.xy), filtered, coverage * params.output.w);
}

// How far light has passed the lens, from 0 at the outline to 1 at its inner edge.
fn lens_progress(progress: f32) -> f32 {
    let outer = pow(clamp(1.0 - progress, 0.0, 1.0), 1.75);
    let inner = pow(max(1.0 - outer, 0.0), 1.25);
    let remaining = max(1.0 - inner, 0.0);
    return 1.0 - remaining * remaining;
}

// Ordered noise within half a step of an 8-bit channel, which keeps the
// highlight's long falloff from banding.
fn dither(position: vec2<f32>) -> f32 {
    let x = u32(position.x) & 7u;
    let y = u32(position.y) & 7u;
    let mixed = x ^ y;
    let order = ((mixed & 4u) >> 2u) | ((y & 4u) >> 1u)
        | ((mixed & 2u) << 1u) | ((y & 2u) << 2u)
        | ((mixed & 1u) << 4u) | ((y & 1u) << 5u);
    return (f32(order) - 31.5) / (64.0 * 255.0);
}

@fragment
fn fs_backdrop_glass(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let edge = surface_edge(position.xy);
    let below = untouched(position.xy);
    let coverage = edge_coverage(edge.distance) * params.output.w;
    if coverage <= 0.0 {
        return below;
    }

    let depth = max(-edge.distance, 0.0);
    let lens_radius = params.refraction.w;
    let band = max(lens_radius, 1.0);
    let progress = clamp(depth / band, 0.0, 1.0);
    let transmission = lens_progress(progress);
    var bend = 0.0;
    if lens_radius > 0.001 && edge.distance <= 0.0 && depth <= lens_radius {
        bend = (1.0 - depth / lens_radius) * (1.0 - transmission);
    }

    let seen = position.xy + params.optics.xy;
    let inward = -edge.normal * bend;
    let red = seen + inward * params.refraction.x;
    let green = seen + inward * params.refraction.y;
    let blue = seen + inward * params.refraction.z;
    let sharp = vec3<f32>(
        read_capture(red - params.origins.zw).r,
        read_capture(green - params.origins.zw).g,
        read_capture(blue - params.origins.zw).b,
    );
    let diffused = vec3<f32>(
        read_source(source_texel(red)).r,
        read_source(source_texel(green)).g,
        read_source(source_texel(blue)).b,
    );
    // The rim keeps its focus while the centre is diffused.
    let blur_weight = params.tone.w;
    let focus = clamp(bend * 0.65, 0.0, 1.0) * (1.0 - blur_weight * 0.45);
    var light = mix(mix(sharp, diffused, blur_weight), sharp, focus);

    let luma = dot(light, vec3<f32>(0.2126, 0.7152, 0.0722));
    light = mix(vec3<f32>(luma), light, params.filtering.w);
    light = (light - 0.5) * params.tone.x + 0.5;
    light = clamp(light * params.tone.y, vec3<f32>(0.0), vec3<f32>(1.0));
    light = mix(light, params.tint.rgb, params.tint.a);

    // A thin lit rim, and a sheen that fades towards the centre.
    let facing = dot(edge.normal, params.optics.zw);
    let rim = clamp(1.5 - depth, 0.0, 1.0) * max(0.1, facing);
    let body = 1.0 - transmission * (1.0 - transmission) * (1.0 - transmission);
    let lobe = max(0.0, max(facing * 0.72, -facing * 0.30));
    let sheen = body * pow(max(1.0 - progress, 0.0), 3.4) * pow(lobe, 3.4);
    var highlight = 0.0;
    if depth <= max(band, 1.5) {
        highlight = clamp(rim + sheen - rim * sheen, 0.0, 1.0);
    }
    let reflected = clamp(highlight * params.tone.z + dither(position.xy), 0.0, 1.0);
    light = clamp(light + (1.0 - light) * reflected, vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(below, vec4<f32>(light, 1.0), coverage);
}
