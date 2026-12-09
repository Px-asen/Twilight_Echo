// AMLL Lyric Effects: Separable Distance Gaussian Blur & Continuous Karaoke Mask HLSL (SM 4.1)

cbuffer LyricBlurParams : register(b0) {
    float2 texel_step;   // (1/w, 0) for H-pass, (0, 1/h) for V-pass
    float sigma;         // blur sigma in px (>= 0.15)
    float radius_px;     // blur radius in px (0.0 .. 4.0)
};

cbuffer LyricKaraokeParams : register(b0) {
    float4 rect_px;      // x, y, width, height
    float4 clip_px;      // mask_x, mask_y, mask_w, mask_h
    float4 viewport_px;  // viewport_w, viewport_h, direction (0=LTR,1=RTL), unused
    float4 mask_metrics; // full_width_px, word_height_px, mask_offset_px, fade_width_ratio
    float4 mask_alphas;  // bright_alpha, dark_alpha, glow_alpha, unused
    float4 sung_color;   // rgb + a
    float4 unsung_color; // rgb + a
};

Texture2D<float4> t_lyric_tex : register(t0);
SamplerState s_lyric_linear   : register(s0);

struct LyricVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
};

LyricVSOut lyric_fullscreen_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    LyricVSOut o;
    o.uv = unit;
    o.position = float4(unit * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    return o;
}

LyricVSOut lyric_karaoke_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    float2 clip_min = max(rect_px.xy, clip_px.xy);
    float2 clip_max = min(rect_px.xy + rect_px.zw, clip_px.xy + clip_px.zw);
    float2 clip_size = max(clip_max - clip_min, float2(0.0f, 0.0f));
    float2 pos_px = clip_min + unit * clip_size;
    float2 vp = max(viewport_px.xy, float2(1.0f, 1.0f));

    LyricVSOut o;
    o.position = float4((pos_px / vp) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    o.uv = (pos_px - rect_px.xy) / max(rect_px.zw, float2(1.0f, 1.0f));
    return o;
}

float4 gaussian_sample(LyricVSOut input, float2 step_uv, float sigma_px, float kernel) {
    float4 result = t_lyric_tex.SampleLevel(s_lyric_linear, saturate(input.uv), 0);
    if (kernel > 0.01f) {
        float s = max(sigma_px, 0.25f);
        float inv_two_s2 = 1.0f / (2.0f * s * s);
        float4 acc = 0.0f;
        float w_sum = 0.0f;
        [unroll]
        for (int i = -6; i <= 6; i++) {
            float offset = float(i) * (kernel / 6.0f);
            float w = exp(-(offset * offset) * inv_two_s2);
            float2 uv = clamp(input.uv + step_uv * offset, 0.001f, 0.999f);
            acc += t_lyric_tex.SampleLevel(s_lyric_linear, uv, 0) * w;
            w_sum += w;
        }
        result = acc / max(w_sum, 1e-5f);
    }
    return result;
}

float4 lyric_blur_ps(LyricVSOut input) : SV_Target {
    return gaussian_sample(input, texel_step, sigma, radius_px);
}

// Clip and saturate only the composited output. Neighbouring samples still contribute
// to the blurred backdrop; text and icons painted after this pass stay sharp.
cbuffer BackdropFilterParams : register(b0) {
    float4 filter_kernel;
    float4 filter_rect;
    float4 filter_style; // radius, saturation, clamp samples to rect
    float4 filter_viewport;
};
float4 backdrop_sample(LyricVSOut input) {
    float4 result = gaussian_sample(input, filter_kernel.xy, filter_kernel.z, filter_kernel.w);
    if (filter_style.z >= 0.5f) {
    // Interior pixel centres avoid sampling the antialiased outer contour.
    // Extend those edge pixels for both passes so a narrow isolated row cannot
    // acquire the neighbouring header or row colour through the Gaussian kernel.
    float2 low = (ceil(filter_rect.xy) + 0.5f) / filter_viewport.xy;
    float2 high = max(low, (floor(filter_rect.xy + filter_rect.zw) - 0.5f) / filter_viewport.xy);
    float4 acc = 0.0f;
    float weight_sum = 0.0f;
    float s = max(filter_kernel.z, 0.25f);
    [unroll]
    for (int i = -6; i <= 6; i++) {
        float offset = float(i) * (filter_kernel.w / 6.0f);
        float weight = exp(-(offset * offset) / (2.0f * s * s));
        float2 uv = clamp(input.uv + filter_kernel.xy * offset, low, high);
        acc += t_lyric_tex.SampleLevel(s_lyric_linear, uv, 0) * weight;
        weight_sum += weight;
    }
        result = acc / max(weight_sum, 1e-5f);
    }
    return result;
}
float4 backdrop_blur_ps(LyricVSOut input) : SV_Target {
    return backdrop_sample(input);
}
float4 backdrop_filter_ps(LyricVSOut input) : SV_Target {
    float2 half_size = filter_rect.zw * 0.5f;
    float r = min(filter_style.x, min(half_size.x, half_size.y));
    float2 d = abs(input.position.xy - filter_rect.xy - half_size) - half_size + r;
    clip(r - length(max(d, 0.0f)));
    float4 c = backdrop_sample(input);
    float y = dot(c.rgb, float3(0.213f, 0.715f, 0.072f));
    return float4(saturate(lerp(y.xxx, c.rgb, filter_style.y)), c.a);
}

float4 lyric_karaoke_ps(LyricVSOut input) : SV_Target {
    float4 glyph = t_lyric_tex.Sample(s_lyric_linear, clamp(input.uv, 0.001f, 0.999f));
    float full_w = max(mask_metrics.x, 1.0f);
    float word_h = max(mask_metrics.y, 1.0f);
    float fade_w = word_h * mask_metrics.w;
    float width_ratio = fade_w / full_w;
    float total_aspect = 2.0f + width_ratio;
    float width_in_total = width_ratio / total_aspect;
    float left_pos = (1.0f - width_in_total) * 0.5f;
    float right_pos = left_pos + width_in_total;

    // Normalize pixel x within the sliding gradient mask of size `total_aspect * full_w` at `mask_offset_px`.
    float grad_w = total_aspect * full_w;
    float x_px = input.uv.x * full_w;
    float rel_x = (x_px - mask_metrics.z) / max(grad_w, 1e-4f);
    float dir_coord = lerp(rel_x, 1.0f - rel_x, step(0.5f, viewport_px.z));
    float sweep = smoothstep(left_pos, right_pos, dir_coord);

    float mask_alpha = lerp(mask_alphas.x, mask_alphas.y, sweep);
    float4 base_tint = lerp(sung_color, unsung_color, sweep);
    float out_alpha = glyph.a * mask_alpha * base_tint.a;
    float3 out_rgb = lerp(glyph.rgb, base_tint.rgb, saturate(base_tint.a));
    // Subtle emphasis glow halo on active sung edge
    out_rgb += sung_color.rgb * (mask_alphas.z * (1.0f - sweep) * glyph.a);
    return float4(saturate(out_rgb), saturate(out_alpha));
}
