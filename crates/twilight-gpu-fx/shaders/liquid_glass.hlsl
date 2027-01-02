// Liquid Glass Optical Refraction, Dual-Kawase Blur, Transmission & Specular HLSL (SM 4.1)

cbuffer KawaseParams : register(b0) {
    float2 kawase_texel_size;
    float kawase_offset;
    float kawase_center_weight;
};

cbuffer GlassUniforms : register(b0) {
    float4 surface_rect_px;     // x, y, width, height in device px
    float4 clip_rect_px;        // mask_x, mask_y, mask_w, mask_h in device px
    float4 viewport_and_elastic;// viewport_w, viewport_h, elastic_x_px, elastic_y_px
    float4 geometry_params;     // corner_radius_px, blur_band_px, scale_r_px, scale_g_px
    float4 optical_params;      // scale_b_px, light_angle_rad, saturation_mul, contrast_transmit
    float4 tone_params;         // luma_mul, specular_strength, tint_opacity, blur_mix_weight
    float4 tint_rgba;           // tint RGB, floating lens (+1 light, -1 dark, 0 regular)
    float4 variant_params;      // body (-1 light transport, 0 default, 1 clear), high_quality_flag, dark_edge_strength, quality_scale
};

Texture2D<float4> t_backdrop_sharp : register(t0);
Texture2D<float4> t_backdrop_blur  : register(t1);
SamplerState s_linear              : register(s0);

static const float REL_INPUT_EXPONENT = 1.75f;
static const float REL_INNER_EXPONENT = 1.25f;
static const float REL_OUTER_EXPONENT = 2.0f;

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
    float4 sum = t_backdrop_sharp.Sample(s_linear, clamp(input.uv, 0.001f, 0.999f)) * kawase_center_weight;
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv - hp, 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + hp, 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv + float2(hp.x, -hp.y), 0.001f, 0.999f));
    sum += t_backdrop_sharp.Sample(s_linear, clamp(input.uv - float2(hp.x, -hp.y), 0.001f, 0.999f));
    return sum / (4.0f + kawase_center_weight);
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

    // The silhouette, refraction and GPUI's shadow cutout must trace the same arc.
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
    // The polished bevel folds a strip of the actual scene back on itself.
    // Its slope must exceed one at the edge and reach zero at the flat center.
    float floating = abs(tint_rgba.w);
    float bevel = (1.0f - t) * (1.0f - t);
    magnitude = lerp(magnitude * min(1.0f, blur_band / safe_r), bevel, floating);
    float2 offset_dir = -normal * magnitude;

    float2 base_uv = input.position.xy / vp;
    float2 elastic_uv = viewport_and_elastic.zw / vp;
    // Displacement map stores `offset * 0.5 + 0.5`, and SVG applies `scale * (ch - 0.5) = (scale * 0.5) * offset`.
    // `scale_{r,g,b}_px` equals `displacementScaleForRadius = 2 * r * strength`, so half_scale equals `r * strength`.
    bool light_player = variant_params.x < 0.0f;
    float clear_variant = saturate(variant_params.x);
    float high_quality = saturate(variant_params.y);
    float quality_scale = clamp(variant_params.w, 0.55f, 1.0f);
    float2 uv_r = clamp(base_uv + elastic_uv + offset_dir * (geometry_params.z * 0.5f * quality_scale) / vp, 0.001f, 0.999f);
    float2 uv_g = clamp(base_uv + elastic_uv + offset_dir * (geometry_params.w * 0.5f * quality_scale) / vp, 0.001f, 0.999f);
    float2 uv_b = clamp(base_uv + elastic_uv + offset_dir * (optical_params.x * 0.5f * quality_scale) / vp, 0.001f, 0.999f);

    float blur_weight = clamp(tone_params.w * lerp(1.0f, 0.55f, clear_variant), 0.0f, 1.0f);
    // Sample sharp along the optical lens rim and smoothly diffused across the clear center.
    float3 refracted = t_backdrop_blur.SampleLevel(s_linear, uv_g, 0).rgb;
    // Diffuse small lettering only within the transport, reusing the shared
    // half-resolution image. The polished edge still samples the sharp scene.
    [branch] if (light_player && blur_weight > 0.0f) {
        float2 reach = min(0.18f * radius, 7.0f) * blur_weight / vp;
        float2 a = float2(reach.x, reach.y * 0.5f);
        float2 b = float2(-reach.x * 0.5f, reach.y);
        float3 surround = t_backdrop_blur.SampleLevel(s_linear, uv_g + a, 0).rgb
                        + t_backdrop_blur.SampleLevel(s_linear, uv_g - a, 0).rgb
                        + t_backdrop_blur.SampleLevel(s_linear, uv_g + b, 0).rgb
                        + t_backdrop_blur.SampleLevel(s_linear, uv_g - b, 0).rgb;
        refracted = (refracted + surround) * 0.2f;
    }
    [branch] if (magnitude > 0.001f || blur_weight < 1.0f) {
        float3 sharp = t_backdrop_sharp.SampleLevel(s_linear, uv_g, 0).rgb;
        [branch] if (magnitude > 0.001f) {
            sharp.r = t_backdrop_sharp.SampleLevel(s_linear, uv_r, 0).r;
            sharp.b = t_backdrop_sharp.SampleLevel(s_linear, uv_b, 0).b;
            if (high_quality > 0.5f) {
                refracted.r = t_backdrop_blur.SampleLevel(s_linear, uv_r, 0).r;
                refracted.b = t_backdrop_blur.SampleLevel(s_linear, uv_b, 0).b;
            }
        }
        float polish = lerp(magnitude * 0.32f, smoothstep(0.03f, 0.80f, bevel), floating);
        refracted = lerp(sharp, refracted, blur_weight * (1.0f - polish));
    }

    // Post-lens optical transmission: saturate * contrast * brightness
    float luma = dot(refracted, float3(0.2126f, 0.7152f, 0.0722f));
    float3 transmitted = lerp(float3(luma, luma, luma), refracted, optical_params.z);
    // Bend the transport's midtones without lifting black a second time.
    float curve = light_player ? 0.94f : 0.78f;
    transmitted -= saturate(tint_rgba.w) * curve * luma * (1.0f - luma);
    transmitted = (transmitted - 0.5f) * optical_params.w + 0.5f;
    transmitted = saturate(transmitted * tone_params.x);
    if (!light_player) {
        transmitted += saturate(tint_rgba.w) * 0.15f * (1.0f - luma);
    }
    // At grazing angles the rim transmits more of the untoned image than the body.
    transmitted = lerp(transmitted, refracted, floating * bevel * (light_player ? 0.90f : 0.68f));

    // Subtle body tint from active surface background color
    transmitted = lerp(transmitted, tint_rgba.rgb, clamp(tone_params.z, 0.0f, 1.0f));
    transmitted *= lerp(1.0f, 0.91f + 0.04f * (1.0f - t), clear_variant * (1.0f - t));

    // A narrow glint and a wider inner shadow follow the contour, not the panel width.
    float2 light_vec = float2(-sin(optical_params.y), cos(optical_params.y));
    float facing = dot(normal, light_vec);
    float lobe = facing * facing * (facing > 0.0f ? 1.0f : 0.62f);
    float rim = 1.0f - smoothstep(0.0f, max(1.65f, blur_band * 0.14f), depth);
    float grazing = bevel;
    float spec = (rim * (0.34f + lobe) + grazing * grazing * 0.26f * lobe) * tone_params.y;
    // Light glass gathers a soft reflection just inside the bright outer contour.
    float reflection = light_player ? (0.32f + 0.65f * lobe) * rim : 0.88f * rim + 0.25f * grazing;
    spec += saturate(tint_rgba.w) * tone_params.y * reflection;
    spec += floating * tone_params.y * (0.5f * lobe * rim + 0.10f * grazing);
    float inner_shadow = grazing * (1.0f - rim) * variant_params.z * lerp(0.23f, 0.11f, floating);
    float3 final_rgb = lerp(transmitted * (1.0f - inner_shadow), 1.0f, saturate(spec));
    final_rgb += bayer_8x8(int2(input.position.xy));
    return float4(saturate(final_rgb), edge_aa);
}

float4 liquid_glass_backdrop_sample_ps(FullscreenVSOut input) : SV_Target {
    float2 vp = max(viewport_and_elastic.xy, float2(1.0f, 1.0f));
    float2 min_uv = surface_rect_px.xy / vp;
    float2 max_uv = (surface_rect_px.xy + surface_rect_px.zw) / vp;
    float2 uv = clamp(lerp(min_uv, max_uv, input.uv), 0.001f, 0.999f);
    return t_backdrop_sharp.SampleLevel(s_linear, uv, 0);
}
