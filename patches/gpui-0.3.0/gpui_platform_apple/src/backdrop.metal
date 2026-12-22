// Generated from gpui_renderer_wgpu/src/backdrop.wgsl. Do not edit; see README.md.
// language: metal2.3
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct type_2 {
    metal::float4 inner[3];
};
struct Params {
    metal::float4 output_rect;
    metal::float4 output;
    metal::float4 origins;
    metal::float4 source_limits;
    metal::float4 capture_limits;
    metal::float4 surface;
    metal::float4 corners;
    metal::float4 filtering;
    type_2 pairs;
    metal::float4 refraction;
    metal::float4 optics;
    metal::float4 tone;
    metal::float4 tint;
    metal::float4 diffusion;
};
struct Edge {
    float distance;
    char _pad1[4];
    metal::float2 normal;
};

metal::float4 read_source(
    metal::float2 texel,
    constant Params& params,
    metal::texture2d<float, metal::access::sample> source_texture,
    metal::sampler linear_sampler
) {
    metal::float4 _e3 = params.source_limits;
    metal::float4 _e7 = params.source_limits;
    metal::float2 limited = metal::clamp(texel, _e3.xy, _e7.zw);
    metal::float2 size = static_cast<metal::float2>(metal::uint2(source_texture.get_width(), source_texture.get_height()));
    metal::float4 _e17 = source_texture.sample(linear_sampler, limited / size, metal::level(0.0));
    return _e17;
}

metal::float4 read_capture(
    metal::float2 texel_1,
    constant Params& params,
    metal::texture2d<float, metal::access::sample> capture_texture,
    metal::sampler linear_sampler
) {
    metal::float4 _e3 = params.capture_limits;
    metal::float4 _e7 = params.capture_limits;
    metal::float2 limited_1 = metal::clamp(texel_1, _e3.xy, _e7.zw);
    metal::float2 size_1 = static_cast<metal::float2>(metal::uint2(capture_texture.get_width(), capture_texture.get_height()));
    metal::float4 _e17 = capture_texture.sample(linear_sampler, limited_1 / size_1, metal::level(0.0));
    return _e17;
}

metal::int2 naga_f2i32(metal::float2 value) {
    return static_cast<metal::int2>(metal::clamp(value, -2147483600.0, 2147483500.0));
}

metal::float4 untouched(
    metal::float2 position_6,
    constant Params& params,
    metal::texture2d<float, metal::access::sample> capture_texture
) {
    metal::float4 _e4 = params.origins;
    metal::float4 _e9 = capture_texture.read(metal::uint2(naga_f2i32(position_6 - _e4.zw)), 0);
    return _e9;
}

metal::float2 source_texel(
    metal::float2 position_7,
    constant Params& params
) {
    metal::float4 _e3 = params.origins;
    float _e9 = params.output.z;
    return (position_7 - _e3.xy) * _e9;
}

metal::float4 blurred(
    metal::float2 position_8,
    constant Params& params,
    metal::texture2d<float, metal::access::sample> source_texture,
    metal::sampler linear_sampler
) {
    metal::float4 color = {};
    int index = 0;
    metal::float2 _e1 = source_texel(position_8, params);
    float center_weight = params.filtering.z;
    metal::float4 _e6 = read_source(_e1, params, source_texture, linear_sampler);
    color = _e6;
    if (center_weight < 1.0) {
        metal::float4 _e10 = color;
        color = _e10 * center_weight;
        bool loop_init = true;
        while(true) {
            if (!loop_init) {
                int _e52 = index;
                index = as_type<int>(as_type<uint>(_e52) + as_type<uint>(1));
            }
            loop_init = false;
            int _e14 = index;
            if (_e14 < 3) {
            } else {
                break;
            }
            {
                int _e19 = index;
                metal::float4 pair = params.pairs.inner[_e19];
                metal::float4 _e24 = params.filtering;
                metal::float2 near = _e24.xy * pair.x;
                metal::float4 _e30 = params.filtering;
                metal::float2 far = _e30.xy * pair.z;
                metal::float4 _e34 = color;
                metal::float4 _e36 = read_source(_e1 - near, params, source_texture, linear_sampler);
                metal::float4 _e38 = read_source(_e1 + near, params, source_texture, linear_sampler);
                color = _e34 + ((_e36 + _e38) * pair.y);
                metal::float4 _e43 = color;
                metal::float4 _e45 = read_source(_e1 - far, params, source_texture, linear_sampler);
                metal::float4 _e47 = read_source(_e1 + far, params, source_texture, linear_sampler);
                color = _e43 + ((_e45 + _e47) * pair.w);
            }
        }
    }
    metal::float4 _e55 = color;
    return _e55;
}

Edge surface_edge(
    metal::float2 position_9,
    constant Params& params
) {
    Edge edge = {};
    bool local_2 = {};
    metal::float4 _e3 = params.surface;
    metal::float2 half_size = _e3.zw * 0.5;
    metal::float4 _e9 = params.surface;
    metal::float2 point = (position_9 - _e9.xy) - half_size;
    bool is_left = point.x < 0.0;
    bool is_top = point.y < 0.0;
    float _e22 = params.corners.w;
    float _e26 = params.corners.x;
    float left_radius = is_top ? _e26 : _e22;
    float _e31 = params.corners.z;
    float _e35 = params.corners.y;
    float right_radius = is_top ? _e35 : _e31;
    float radius = is_left ? left_radius : right_radius;
    metal::float2 outward = metal::float2(is_left ? -1.0 : 1.0, is_top ? -1.0 : 1.0);
    metal::float2 corner = (metal::abs(point) - half_size) + metal::float2(radius);
    edge.distance = (metal::min(metal::max(corner.x, corner.y), 0.0) + metal::length(metal::max(corner, metal::float2(0.0)))) - radius;
    if (corner.x > 0.0) {
        local_2 = corner.y > 0.0;
    } else {
        local_2 = false;
    }
    bool _e71 = local_2;
    if (_e71) {
        edge.normal = outward * metal::normalize(corner);
    } else {
        if (corner.x > corner.y) {
            edge.normal = metal::float2(outward.x, 0.0);
        } else {
            edge.normal = metal::float2(0.0, outward.y);
        }
    }
    Edge _e86 = edge;
    return _e86;
}

float edge_coverage(
    float distance
) {
    return metal::clamp(0.5 - distance, 0.0, 1.0);
}

float lens_progress(
    float progress
) {
    float outer = metal::pow(metal::clamp(1.0 - progress, 0.0, 1.0), 1.75);
    float inner = metal::pow(metal::max(1.0 - outer, 0.0), 1.25);
    float remaining = metal::max(1.0 - inner, 0.0);
    return 1.0 - (remaining * remaining);
}

uint naga_f2u32(float value) {
    return static_cast<uint>(metal::clamp(value, 0.0, 4294967000.0));
}

float dither(
    metal::float2 position_10
) {
    uint x = naga_f2u32(position_10.x) & 7u;
    uint y = naga_f2u32(position_10.y) & 7u;
    uint mixed = x ^ y;
    uint order = ((((((mixed & 4u) >> 2u) | ((y & 4u) >> 1u)) | ((mixed & 2u) << 1u)) | ((y & 2u) << 2u)) | ((mixed & 1u) << 4u)) | ((y & 1u) << 5u);
    return (static_cast<float>(order) - 31.5) / 16320.0;
}

struct vs_backdropInput {
};
struct vs_backdropOutput {
    metal::float4 member [[position]];
};
vertex vs_backdropOutput vs_backdrop(
  uint vertex_ [[vertex_id]]
, constant Params& params [[buffer(0)]]
) {
    metal::float2 unit = metal::float2(static_cast<float>(vertex_ & 1u), static_cast<float>(vertex_ >> 1u));
    metal::float4 _e10 = params.output_rect;
    metal::float4 _e14 = params.output_rect;
    metal::float2 position_11 = _e10.xy + (unit * _e14.zw);
    metal::float4 _e20 = params.output;
    metal::float2 device_position = ((position_11 / _e20.xy) * metal::float2(2.0, -2.0)) + metal::float2(-1.0, 1.0);
    return vs_backdropOutput { metal::float4(device_position, 0.0, 1.0) };
}


struct fs_backdrop_blurInput {
};
struct fs_backdrop_blurOutput {
    metal::float4 member_1 [[color(0)]];
};
fragment fs_backdrop_blurOutput fs_backdrop_blur(
  metal::float4 position [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    metal::float4 _e2 = blurred(position.xy, params, source_texture, linear_sampler);
    return fs_backdrop_blurOutput { _e2 };
}


struct fs_backdrop_kawase_downInput {
};
struct fs_backdrop_kawase_downOutput {
    metal::float4 member_2 [[color(0)]];
};
fragment fs_backdrop_kawase_downOutput fs_backdrop_kawase_down(
  metal::float4 position_1 [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    metal::float4 sum = {};
    metal::float2 _e2 = source_texel(position_1.xy, params);
    float spread = params.diffusion.x;
    metal::float2 mirrored = metal::float2(spread, -(spread));
    metal::float4 _e9 = read_source(_e2, params, source_texture, linear_sampler);
    sum = _e9 * 4.0;
    metal::float4 _e13 = sum;
    metal::float4 _e16 = read_source(_e2 - metal::float2(spread), params, source_texture, linear_sampler);
    sum = _e13 + _e16;
    metal::float4 _e18 = sum;
    metal::float4 _e21 = read_source(_e2 + metal::float2(spread), params, source_texture, linear_sampler);
    sum = _e18 + _e21;
    metal::float4 _e23 = sum;
    metal::float4 _e25 = read_source(_e2 + mirrored, params, source_texture, linear_sampler);
    sum = _e23 + _e25;
    metal::float4 _e27 = sum;
    metal::float4 _e29 = read_source(_e2 - mirrored, params, source_texture, linear_sampler);
    sum = _e27 + _e29;
    metal::float4 _e31 = sum;
    return fs_backdrop_kawase_downOutput { _e31 * 0.125 };
}


struct fs_backdrop_kawase_upInput {
};
struct fs_backdrop_kawase_upOutput {
    metal::float4 member_3 [[color(0)]];
};
fragment fs_backdrop_kawase_upOutput fs_backdrop_kawase_up(
  metal::float4 position_2 [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    metal::float4 sum_1 = {};
    metal::float2 _e2 = source_texel(position_2.xy, params);
    float spread_1 = params.diffusion.x;
    metal::float2 horizontal = metal::float2(2.0 * spread_1, 0.0);
    metal::float2 vertical = metal::float2(0.0, 2.0 * spread_1);
    metal::float2 mirrored_1 = metal::float2(spread_1, -(spread_1));
    metal::float4 _e18 = read_source(_e2 - horizontal, params, source_texture, linear_sampler);
    metal::float4 _e20 = read_source(_e2 + horizontal, params, source_texture, linear_sampler);
    sum_1 = _e18 + _e20;
    metal::float4 _e23 = sum_1;
    metal::float4 _e25 = read_source(_e2 - vertical, params, source_texture, linear_sampler);
    metal::float4 _e27 = read_source(_e2 + vertical, params, source_texture, linear_sampler);
    sum_1 = _e23 + (_e25 + _e27);
    metal::float4 _e30 = sum_1;
    metal::float4 _e33 = read_source(_e2 - metal::float2(spread_1), params, source_texture, linear_sampler);
    metal::float4 _e36 = read_source(_e2 + metal::float2(spread_1), params, source_texture, linear_sampler);
    sum_1 = _e30 + ((_e33 + _e36) * 2.0);
    metal::float4 _e41 = sum_1;
    metal::float4 _e43 = read_source(_e2 - mirrored_1, params, source_texture, linear_sampler);
    metal::float4 _e45 = read_source(_e2 + mirrored_1, params, source_texture, linear_sampler);
    sum_1 = _e41 + ((_e43 + _e45) * 2.0);
    metal::float4 _e50 = sum_1;
    return fs_backdrop_kawase_upOutput { _e50 / metal::float4(12.0) };
}


struct fs_backdrop_sampleInput {
};
struct fs_backdrop_sampleOutput {
    metal::float4 member_4 [[color(0)]];
};
fragment fs_backdrop_sampleOutput fs_backdrop_sample(
  metal::float4 position_3 [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    metal::float4 _e4 = params.output;
    metal::float2 unit_1 = position_3.xy / _e4.xy;
    metal::float4 _e9 = params.surface;
    metal::float4 _e13 = params.surface;
    metal::float4 _e17 = read_source(_e9.xy + (unit_1 * _e13.zw), params, source_texture, linear_sampler);
    return fs_backdrop_sampleOutput { _e17 };
}


struct fs_backdrop_filterInput {
};
struct fs_backdrop_filterOutput {
    metal::float4 member_5 [[color(0)]];
};
fragment fs_backdrop_filterOutput fs_backdrop_filter(
  metal::float4 position_4 [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
, metal::texture2d<float, metal::access::sample> capture_texture [[texture(1)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    Edge _e2 = surface_edge(position_4.xy, params);
    float _e4 = edge_coverage(_e2.distance);
    metal::float4 _e6 = blurred(position_4.xy, params, source_texture, linear_sampler);
    float luma = metal::dot(_e6.xyz, metal::float3(0.213, 0.715, 0.072));
    float _e18 = params.filtering.w;
    metal::float3 saturated = metal::mix(metal::float3(luma), _e6.xyz, _e18);
    metal::float4 filtered = metal::float4(metal::clamp(saturated, metal::float3(0.0), metal::float3(1.0)), _e6.w);
    metal::float4 _e28 = untouched(position_4.xy, params, capture_texture);
    float _e32 = params.output.w;
    return fs_backdrop_filterOutput { metal::mix(_e28, filtered, _e4 * _e32) };
}


struct fs_backdrop_glassInput {
};
struct fs_backdrop_glassOutput {
    metal::float4 member_6 [[color(0)]];
};
fragment fs_backdrop_glassOutput fs_backdrop_glass(
  metal::float4 position_5 [[position]]
, constant Params& params [[buffer(0)]]
, metal::texture2d<float, metal::access::sample> source_texture [[texture(0)]]
, metal::texture2d<float, metal::access::sample> capture_texture [[texture(1)]]
) {
    constexpr metal::sampler linear_sampler(
        metal::s_address::clamp_to_edge,
        metal::t_address::clamp_to_edge,
        metal::r_address::clamp_to_edge,
        metal::mag_filter::linear,
        metal::min_filter::linear,
        metal::coord::normalized
    );
    float bend = 0.0;
    bool local = {};
    bool local_1 = {};
    metal::float3 light = {};
    float highlight = 0.0;
    Edge _e2 = surface_edge(position_5.xy, params);
    metal::float4 _e4 = untouched(position_5.xy, params, capture_texture);
    float _e6 = edge_coverage(_e2.distance);
    float _e10 = params.output.w;
    float coverage = _e6 * _e10;
    if (coverage <= 0.0) {
        return fs_backdrop_glassOutput { _e4 };
    }
    float depth = metal::max(-(_e2.distance), 0.0);
    float lens_radius = params.refraction.w;
    float band = metal::max(lens_radius, 1.0);
    float progress_1 = metal::clamp(depth / band, 0.0, 1.0);
    float _e28 = lens_progress(progress_1);
    if (lens_radius > 0.001) {
        local = _e2.distance <= 0.0;
    } else {
        local = false;
    }
    bool _e39 = local;
    if (_e39) {
        local_1 = depth <= lens_radius;
    } else {
        local_1 = false;
    }
    bool _e44 = local_1;
    if (_e44) {
        bend = (1.0 - (depth / lens_radius)) * (1.0 - _e28);
    }
    metal::float4 _e54 = params.optics;
    metal::float2 seen = position_5.xy + _e54.xy;
    float _e59 = bend;
    metal::float2 inward = -(_e2.normal) * _e59;
    float _e64 = params.refraction.x;
    metal::float2 red = seen + (inward * _e64);
    float _e70 = params.refraction.y;
    metal::float2 green = seen + (inward * _e70);
    float _e76 = params.refraction.z;
    metal::float2 blue = seen + (inward * _e76);
    metal::float4 _e81 = params.origins;
    metal::float4 _e84 = read_capture(red - _e81.zw, params, capture_texture, linear_sampler);
    metal::float4 _e88 = params.origins;
    metal::float4 _e91 = read_capture(green - _e88.zw, params, capture_texture, linear_sampler);
    metal::float4 _e95 = params.origins;
    metal::float4 _e98 = read_capture(blue - _e95.zw, params, capture_texture, linear_sampler);
    metal::float3 sharp = metal::float3(_e84.x, _e91.y, _e98.z);
    metal::float2 _e101 = source_texel(red, params);
    metal::float4 _e102 = read_source(_e101, params, source_texture, linear_sampler);
    metal::float2 _e104 = source_texel(green, params);
    metal::float4 _e105 = read_source(_e104, params, source_texture, linear_sampler);
    metal::float2 _e107 = source_texel(blue, params);
    metal::float4 _e108 = read_source(_e107, params, source_texture, linear_sampler);
    metal::float3 diffused = metal::float3(_e102.x, _e105.y, _e108.z);
    float blur_weight = params.tone.w;
    float _e115 = bend;
    float focus = metal::clamp(_e115 * 0.65, 0.0, 1.0) * (1.0 - (blur_weight * 0.45));
    light = metal::mix(metal::mix(sharp, diffused, blur_weight), sharp, focus);
    metal::float3 _e129 = light;
    float luma_1 = metal::dot(_e129, metal::float3(0.2126, 0.7152, 0.0722));
    metal::float3 _e136 = light;
    float _e140 = params.filtering.w;
    light = metal::mix(metal::float3(luma_1), _e136, _e140);
    metal::float3 _e142 = light;
    float _e149 = params.tone.x;
    light = ((_e142 - metal::float3(0.5)) * _e149) + metal::float3(0.5);
    metal::float3 _e154 = light;
    float _e158 = params.tone.y;
    light = metal::clamp(_e154 * _e158, metal::float3(0.0), metal::float3(1.0));
    metal::float3 _e165 = light;
    metal::float4 _e168 = params.tint;
    float _e173 = params.tint.w;
    light = metal::mix(_e165, _e168.xyz, _e173);
    metal::float4 _e178 = params.optics;
    float facing = metal::dot(_e2.normal, _e178.zw);
    float rim = metal::clamp(1.5 - depth, 0.0, 1.0) * metal::max(0.1, facing);
    float body = 1.0 - ((_e28 * (1.0 - _e28)) * (1.0 - _e28));
    float lobe = metal::max(0.0, metal::max(facing * 0.72, -(facing) * 0.3));
    float sheen = (body * metal::pow(metal::max(1.0 - progress_1, 0.0), 3.4)) * metal::pow(lobe, 3.4);
    if (depth <= metal::max(band, 1.5)) {
        highlight = metal::clamp((rim + sheen) - (rim * sheen), 0.0, 1.0);
    }
    float _e226 = highlight;
    float _e230 = params.tone.z;
    float _e233 = dither(position_5.xy);
    float reflected = metal::clamp((_e226 * _e230) + _e233, 0.0, 1.0);
    metal::float3 _e238 = light;
    metal::float3 _e239 = light;
    light = metal::clamp(_e238 + ((metal::float3(1.0) - _e239) * reflected), metal::float3(0.0), metal::float3(1.0));
    metal::float3 _e250 = light;
    return fs_backdrop_glassOutput { metal::mix(_e4, metal::float4(_e250, 1.0), coverage) };
}
