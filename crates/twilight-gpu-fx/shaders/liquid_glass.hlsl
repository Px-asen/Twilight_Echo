// Liquid Glass Optical Refraction, Dual-Kawase Blur, Transmission & Specular HLSL (SM 4.1)

cbuffer KawaseParams : register(b0) {
    float2 kawase_texel_size;
    float kawase_offset;
    float kawase_pad;
};

cbuffer GlassUniforms : register(b0) {
    float4 surface_rect_px;     // x, y, width, height in device px
    float4 clip_rect_px;        // mask_x, mask_y, mask_w, mask_h in device px
    float4 viewport_and_elastic;// viewport_w, viewport_h, elastic_x_px, elastic_y_px
    float4 geometry_params;     // corner_radius_px, blur_band_px, scale_r_px, scale_g_px
    float4 optical_params;      // scale_b_px, light_angle_rad, saturation_mul, contrast_transmit
    float4 tone_params;         // luma_mul, specular_strength, tint_opacity, blur_mix_weight
    float4 tint_rgba;           // tint_r, tint_g, tint_b, padding
};

Texture2D<float4> t_backdrop_sharp : register(t0);
Texture2D<float4> t_backdrop_blur  : register(t1);
SamplerState s_linear              : register(s0);

static const float M_PI_F = 3.1415926535f;
static const float REL_INPUT_EXPONENT = 1.75f;
static const float REL_INNER_EXPONENT = 1.25f;
static const float REL_OUTER_EXPONENT = 2.0f;
static const float SPECULAR_EDGE_BAND_PX = 1.5f;
static const float SPECULAR_EXPONENT = 3.4f;
static const float SPECULAR_MIN_INCIDENCE = 0.1f;
static const float SPECULAR_PRIMARY_LOBE = 0.72f;
static const float SPECULAR_COUNTER_LOBE = 0.30f;

struct FullscreenVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
};

FullscreenVSOut fullscreen_quad_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    FullscreenVSOut o;
    o.uv = unit;
    o.position = float4(unit * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    return o;
}

float4 kawase_down_ps(FullscreenVSOut input) : SV_Target {
    float2 hp = kawase_texel_size * kawase_offset;
    float4 sum = t_backdrop_sharp.Sample(s_linear, clamp(input.uv, 0.001f, 0.999f)) * 4.0f;
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv - hp, 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + hp, 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(hp.x, -hp.y), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv - float2(hp.x, -hp.y), 0.001f, 0.999f));
    return sum * 0.125f;
}

float4 kawase_up_ps(FullscreenVSOut input) : SV_Target {
    float2 hp = kawase_texel_size * kawase_offset;
    float4 sum = t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(-hp.x * 2.0f, 0.0f), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(-hp.x, hp.y), 0.001f, 0.999f)) * 2.0f;
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(0.0f, hp.y * 2.0f), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(hp.x, hp.y), 0.001f, 0.999f)) * 2.0f;
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(hp.x * 2.0f, 0.0f), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(hp.x, -hp.y), 0.001f, 0.999f)) * 2.0f;
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(0.0f, -hp.y * 2.0f), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(-hp.x, -hp.y), 0.001f, 0.999f)) * 2.0f;
    return sum / 12.0f;
}

FullscreenVSOut liquid_glass_composite_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    float2 clip_min = max(surface_rect_px.xy, clip_rect_px.xy);
    float2 clip_max = min(surface_rect_px.xy + surface_rect_px.zw, clip_rect_px.xy + clip_rect_px.zw);
    float2 clip_size = max(clip_max - clip_min, float2(0.0f, 0.0f));
    float2 pos_px = clip_min + unit * clip_size;
    float2 vp = max(viewport_and_elastic.xy, float2(1.0f, 1.0f));
    float2 ndc = (pos_px / vp) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f);

    FullscreenVSOut o;
    o.position = float4(ndc, 0.0f, 1.0f);
    o.uv = pos_px / vp;
    return o;
}

float rounded_rect_sdf(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return min(max(q.x, q.y), 0.0f) + length(max(q, float2(0.0f, 0.0f))) - radius;
}

float2 sdf_normal(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    float2 s = float2(p.x < 0.0f ? -1.0f : 1.0f, p.y < 0.0f ? -1.0f : 1.0f);
    float2 corner_n = s * (q / max(length(q), 1e-6f));
    float2 edge_n = (q.x > q.y) ? float2(s.x, 0.0f) : float2(0.0f, s.y);
    float is_corner = step(0.0f, q.x) * step(0.0f, q.y) * step(1e-6f, length(q));
    return lerp(edge_n, corner_n, is_corner);
}

float liquid_rel(float t) {
    float one_minus_t = clamp(1.0f - t, 0.0f, 1.0f);
    float normalized = pow(one_minus_t, REL_INPUT_EXPONENT);
    float inner = pow(max(1.0f - normalized, 0.0f), REL_INNER_EXPONENT);
    return 1.0f - pow(max(1.0f - inner, 0.0f), REL_OUTER_EXPONENT);
}

float bayer_8x8(int2 px) {
    int x = px.x & 7;
    int y = px.y & 7;
    int x4 = x ^ y;
    int b0 = (y & 1) | ((x4 & 1) << 1);
    int b1 = ((y >> 1) & 1) | (((x4 >> 1) & 1) << 1);
    int b2 = ((y >> 2) & 1) | (((x4 >> 2) & 1) << 1);
    // Standard 6-bit interleaved Bayer lookup via XOR bit reverse
    int d = ((x4 & 4) >> 2)
          | ((y & 4) >> 1)
          | ((x4 & 2) << 1)
          | ((y & 2) << 2)
          | ((x4 & 1) << 4)
          | ((y & 1) << 5);
    return (float(d) - 31.5f) / (64.0f * 255.0f);
}

float4 liquid_glass_composite_ps(FullscreenVSOut input) : SV_Target {
    float2 vp = max(viewport_and_elastic.xy, float2(1.0f, 1.0f));
    float2 half_size = surface_rect_px.zw * 0.5f;
    float radius = clamp(geometry_params.x, 0.0f, min(half_size.x, half_size.y));
    float blur_band = max(geometry_params.y, 1e-4f);
    float2 local_px = input.position.xy - (surface_rect_px.xy + half_size);

    float d = rounded_rect_sdf(local_px, half_size, radius);
    float edge_aa = saturate(0.5f - d);
    if (edge_aa <= 0.001f) {
        return float4(0.0f, 0.0f, 0.0f, 0.0f);
    }

    float2 normal = sdf_normal(local_px, half_size, radius);
    float depth = max(0.0f, -d);
    float safe_r = max(radius, 1e-4f);
    float refr_dist = min(safe_r, max(0.0f, safe_r + d));
    float t = clamp(depth / blur_band, 0.0f, 1.0f);
    float rel = liquid_rel(t);
    float in_band = step(0.001f, radius) * step(depth, min(safe_r, blur_band)) * step(d, 0.0f);
    float magnitude = (refr_dist / safe_r) * (1.0f - rel) * in_band;
    float2 offset_dir = -normal * magnitude;

    float2 base_uv = input.position.xy / vp;
    float2 elastic_uv = viewport_and_elastic.zw / vp;
    // Displacement map stores `offset * 0.5 + 0.5`, and SVG applies `scale * (ch - 0.5) = (scale * 0.5) * offset`.
    // `scale_{r,g,b}_px` equals `displacementScaleForRadius = 2 * r * strength`, so half_scale equals `r * strength`.
    float2 uv_r = clamp(base_uv + elastic_uv + offset_dir * (geometry_params.z * 0.5f) / vp, 0.001f, 0.999f);
    float2 uv_g = clamp(base_uv + elastic_uv + offset_dir * (geometry_params.w * 0.5f) / vp, 0.001f, 0.999f);
    float2 uv_b = clamp(base_uv + elastic_uv + offset_dir * (optical_params.x * 0.5f) / vp, 0.001f, 0.999f);

    float blur_weight = clamp(tone_params.w, 0.0f, 1.0f);
    // Sample sharp along the optical lens rim and smoothly diffused across the clear center.
    float rim_sharp_mix = saturate(magnitude * 0.65f) * (1.0f - blur_weight * 0.45f);

    float3 sharp_rgb = float3(
        t_backdrop_sharp.Sample(s_linear, uv_r).r,
        t_backdrop_sharp.Sample(s_linear, uv_g).g,
        t_backdrop_sharp.Sample(s_linear, uv_b).b
    );
    float3 blur_rgb = float3(
        t_backdrop_blur.Sample(s_linear, uv_r).r,
        t_backdrop_blur.Sample(s_linear, uv_g).g,
        t_backdrop_blur.Sample(s_linear, uv_b).b
    );
    float3 refracted = lerp(lerp(sharp_rgb, blur_rgb, blur_weight), sharp_rgb, rim_sharp_mix);

    // Post-lens optical transmission: saturate * contrast * brightness
    float luma = dot(refracted, float3(0.2126f, 0.7152f, 0.0722f));
    float3 transmitted = lerp(float3(luma, luma, luma), refracted, optical_params.z);
    transmitted = (transmitted - 0.5f) * optical_params.w + 0.5f;
    transmitted = saturate(transmitted * tone_params.x);

    // Subtle body tint from active surface background color
    transmitted = lerp(transmitted, tint_rgba.rgb, clamp(tone_params.z, 0.0f, 1.0f));

    // Directional rim + inward sheen highlight
    float2 light_vec = float2(-sin(optical_params.y), cos(optical_params.y));
    float facing = dot(normal, light_vec);
    float rim_band = clamp(SPECULAR_EDGE_BAND_PX - depth, 0.0f, 1.0f);
    float rim = rim_band * max(SPECULAR_MIN_INCIDENCE, facing);
    float body_weight = 1.0f - rel * pow(max(1.0f - rel, 0.0f), 2.0f);
    float falloff = pow(max(1.0f - t, 0.0f), SPECULAR_EXPONENT);
    float lobe = max(0.0f, max(facing * SPECULAR_PRIMARY_LOBE, -facing * SPECULAR_COUNTER_LOBE));
    float sheen = body_weight * falloff * pow(lobe, SPECULAR_EXPONENT);
    float spec_intensity = clamp(rim + sheen - rim * sheen, 0.0f, 1.0f) * step(depth, max(blur_band, SPECULAR_EDGE_BAND_PX));
    float spec_alpha = clamp(spec_intensity * tone_params.y + bayer_8x8(int2(input.position.xy)), 0.0f, 1.0f);

    float3 final_rgb = transmitted + (1.0f - transmitted) * spec_alpha;
    return float4(saturate(final_rgb), edge_aa);
}

float4 liquid_glass_backdrop_sample_ps(FullscreenVSOut input) : SV_Target {
    float2 vp = max(viewport_and_elastic.xy, float2(1.0f, 1.0f));
    float2 min_uv = surface_rect_px.xy / vp;
    float2 max_uv = (surface_rect_px.xy + surface_rect_px.zw) / vp;
    float2 uv = clamp(lerp(min_uv, max_uv, input.uv), 0.001f, 0.999f);
    return t_backdrop_sharp.SampleLevel(s_linear, uv, 0);
}
