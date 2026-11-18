// Apple Music Fluid Cover Backdrop — 4-Pass Branch-Free OkLab HLSL (SM 4.1)

cbuffer FluidSceneUniforms : register(b0) {
    float4 scene_params;       // x = phase, y = swell, z = transition, w = pad
    float4 prev_anchors[5];    // xyz = OkLab (L, a, b)
    float4 curr_anchors[5];    // xyz = OkLab (L, a, b)
};

cbuffer FluidBlurUniforms : register(b0) {
    float2 blur_step;
    float2 blur_pad;
};

cbuffer FluidPresentUniforms : register(b0) {
    float4 rect_px;            // x, y, width, height
    float4 clip_px;            // mask_x, mask_y, mask_w, mask_h
    float4 corner_radii;       // tl, tr, br, bl
    float4 view_phase_swell;   // viewport_w, viewport_h, phase, swell
    float4 tone_params;        // min_l, max_l, chroma_allow, tone_scale
    float4 opacity_pad;        // x = opacity, yzw = pad
};

Texture2D<float4> t_fluid_tex0 : register(t0);
Texture2D<float4> t_fluid_tex1 : register(t1);
SamplerState s_fluid_linear    : register(s0);

struct FluidVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
};

FluidVSOut fluid_fbo_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    FluidVSOut o;
    o.uv = unit;
    o.position = float4(unit * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    return o;
}

FluidVSOut fluid_present_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    float2 clip_min = max(rect_px.xy, clip_px.xy);
    float2 clip_max = min(rect_px.xy + rect_px.zw, clip_px.xy + clip_px.zw);
    float2 clip_size = max(clip_max - clip_min, float2(0.0f, 0.0f));
    float2 pos_px = clip_min + unit * clip_size;
    float2 vp = max(view_phase_swell.xy, float2(1.0f, 1.0f));

    FluidVSOut o;
    o.position = float4((pos_px / vp) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    o.uv = (pos_px - rect_px.xy) / max(rect_px.zw, float2(1.0f, 1.0f));
    return o;
}

float2 rotate2d(float2 p, float angle) {
    float s = sin(angle);
    float c = cos(angle);
    return float2(p.x * c - p.y * s, p.x * s + p.y * c);
}

float srgb_to_linear_ch(float c) {
    float v = clamp(c, 0.0f, 1.0f);
    float hi = pow(max((v + 0.055f) / 1.055f, 0.0001f), 2.4f);
    return lerp(v / 12.92f, hi, step(0.04045f, v));
}

float3 srgb_vec_to_oklab(float3 srgb) {
    float3 lin = float3(
        srgb_to_linear_ch(srgb.r),
        srgb_to_linear_ch(srgb.g),
        srgb_to_linear_ch(srgb.b)
    );
    float l = pow(max(0.00001f, 0.4122214708f * lin.r + 0.5363325363f * lin.g + 0.0514459929f * lin.b), 0.33333333f);
    float m = pow(max(0.00001f, 0.2119034982f * lin.r + 0.6806995451f * lin.g + 0.1073969566f * lin.b), 0.33333333f);
    float s = pow(max(0.00001f, 0.0883024619f * lin.r + 0.2817188376f * lin.g + 0.6299787005f * lin.b), 0.33333333f);
    return float3(
        0.2104542553f * l + 0.7936177850f * m - 0.0040720468f * s,
        1.9779984951f * l - 2.4285922050f * m + 0.4505937099f * s,
        0.0259040371f * l + 0.7827717662f * m - 0.8086757660f * s
    );
}

float3 over_sprite_curr(
    float3 dst_lab,
    float2 uv,
    float2 center,
    float scale,
    float rot,
    float2 sub_center,
    float sub_zoom,
    float3 anchor_lab,
    float anchor_mix,
    float feather,
    float opacity
) {
    float2 local = rotate2d((uv - center) / scale, rot);
    float2 d_box = max(abs(local) - float2(0.30f, 0.30f), float2(0.0f, 0.0f));
    float mask = (1.0f - smoothstep(0.0f, feather, length(d_box))) * opacity;
    float2 sample_uv = clamp(sub_center + local * sub_zoom, 0.02f, 0.98f);
    float3 tex_lab = srgb_vec_to_oklab(t_fluid_tex1.Sample(s_fluid_linear, sample_uv).rgb);
    float3 sprite_lab = lerp(tex_lab, anchor_lab, anchor_mix);
    return lerp(dst_lab, sprite_lab, mask);
}

float3 over_sprite_prev(
    float3 dst_lab,
    float2 uv,
    float2 center,
    float scale,
    float rot,
    float2 sub_center,
    float sub_zoom,
    float3 anchor_lab,
    float anchor_mix,
    float feather,
    float opacity
) {
    float2 local = rotate2d((uv - center) / scale, rot);
    float2 d_box = max(abs(local) - float2(0.30f, 0.30f), float2(0.0f, 0.0f));
    float mask = (1.0f - smoothstep(0.0f, feather, length(d_box))) * opacity;
    float2 sample_uv = clamp(sub_center + local * sub_zoom, 0.02f, 0.98f);
    float3 tex_lab = srgb_vec_to_oklab(t_fluid_tex0.Sample(s_fluid_linear, sample_uv).rgb);
    float3 sprite_lab = lerp(tex_lab, anchor_lab, anchor_mix);
    return lerp(dst_lab, sprite_lab, mask);
}

float3 eval_scene_curr(float2 uv, float phase, float swell) {
    float2 base_local = rotate2d((uv - 0.5f) / 1.38f, phase * 0.12f);
    float3 base_tex_lab = srgb_vec_to_oklab(t_fluid_tex1.Sample(s_fluid_linear, clamp(base_local + 0.5f, 0.02f, 0.98f)).rgb);
    float3 lab = lerp(curr_anchors[4].xyz, base_tex_lab, 0.72f);

    lab = over_sprite_curr(
        lab, uv,
        float2(0.26f + 0.13f * cos(phase * 0.27f), 0.32f + 0.13f * sin(phase * 0.23f)),
        0.92f, -phase * 0.24f,
        float2(0.30f, 0.30f), 0.65f, curr_anchors[0].xyz, 0.58f, 0.24f, 0.96f
    );
    lab = over_sprite_curr(
        lab, uv,
        float2(0.74f - 0.15f * cos(phase * 0.31f + 0.8f), 0.34f + 0.16f * sin(phase * 0.25f + 0.5f)),
        0.84f, phase * 0.29f + 0.7f,
        float2(0.70f, 0.32f), 0.62f, curr_anchors[1].xyz, 0.64f, 0.24f, 0.94f
    );
    lab = over_sprite_curr(
        lab, uv,
        float2(0.32f + 0.18f * sin(phase * 0.35f + 1.7f), 0.74f - 0.14f * cos(phase * 0.29f + 1.2f)),
        0.80f, -phase * 0.33f + 1.5f,
        float2(0.32f, 0.70f), 0.62f, curr_anchors[2].xyz, 0.62f, 0.23f, 0.92f
    );
    lab = over_sprite_curr(
        lab, uv,
        float2(0.68f - 0.18f * sin(phase * 0.41f + 2.4f), 0.68f + 0.16f * cos(phase * 0.36f + 2.0f)),
        0.66f, phase * 0.38f + 2.3f,
        float2(0.68f, 0.68f), 0.58f, curr_anchors[3].xyz, 0.68f, 0.22f, min(1.0f, 0.90f + 0.06f * swell)
    );

    float2 deep_pos = float2(0.82f - 0.16f * cos(phase * 0.19f), 0.82f - 0.14f * sin(phase * 0.17f));
    float deep_mask = (1.0f - smoothstep(0.06f, 0.46f, length(uv - deep_pos))) * 0.76f;
    return lerp(lab, curr_anchors[4].xyz, deep_mask);
}

float3 eval_scene_prev(float2 uv, float phase, float swell) {
    float2 base_local = rotate2d((uv - 0.5f) / 1.38f, phase * 0.12f);
    float3 base_tex_lab = srgb_vec_to_oklab(t_fluid_tex0.Sample(s_fluid_linear, clamp(base_local + 0.5f, 0.02f, 0.98f)).rgb);
    float3 lab = lerp(prev_anchors[4].xyz, base_tex_lab, 0.72f);

    lab = over_sprite_prev(
        lab, uv,
        float2(0.26f + 0.13f * cos(phase * 0.27f), 0.32f + 0.13f * sin(phase * 0.23f)),
        0.92f, -phase * 0.24f,
        float2(0.30f, 0.30f), 0.65f, prev_anchors[0].xyz, 0.58f, 0.24f, 0.96f
    );
    lab = over_sprite_prev(
        lab, uv,
        float2(0.74f - 0.15f * cos(phase * 0.31f + 0.8f), 0.34f + 0.16f * sin(phase * 0.25f + 0.5f)),
        0.84f, phase * 0.29f + 0.7f,
        float2(0.70f, 0.32f), 0.62f, prev_anchors[1].xyz, 0.64f, 0.24f, 0.94f
    );
    lab = over_sprite_prev(
        lab, uv,
        float2(0.32f + 0.18f * sin(phase * 0.35f + 1.7f), 0.74f - 0.14f * cos(phase * 0.29f + 1.2f)),
        0.80f, -phase * 0.33f + 1.5f,
        float2(0.32f, 0.70f), 0.62f, prev_anchors[2].xyz, 0.62f, 0.23f, 0.92f
    );
    lab = over_sprite_prev(
        lab, uv,
        float2(0.68f - 0.18f * sin(phase * 0.41f + 2.4f), 0.68f + 0.16f * cos(phase * 0.36f + 2.0f)),
        0.66f, phase * 0.38f + 2.3f,
        float2(0.68f, 0.68f), 0.58f, prev_anchors[3].xyz, 0.68f, 0.22f, min(1.0f, 0.90f + 0.06f * swell)
    );

    float2 deep_pos = float2(0.82f - 0.16f * cos(phase * 0.19f), 0.82f - 0.14f * sin(phase * 0.17f));
    float deep_mask = (1.0f - smoothstep(0.06f, 0.46f, length(uv - deep_pos))) * 0.76f;
    return lerp(lab, prev_anchors[4].xyz, deep_mask);
}

float4 fluid_scene_ps(FluidVSOut input) : SV_Target {
    float3 curr_lab = eval_scene_curr(input.uv, scene_params.x, scene_params.y);
    float3 prev_lab = eval_scene_prev(input.uv, scene_params.x - 0.35f, scene_params.y);
    float3 lab = lerp(prev_lab, curr_lab, clamp(scene_params.z, 0.0f, 1.0f));
    return float4(
        clamp(lab.x, 0.0f, 1.0f),
        clamp(lab.y + 0.5f, 0.0f, 1.0f),
        clamp(lab.z + 0.5f, 0.0f, 1.0f),
        1.0f
    );
}

float4 fluid_blur_ps(FluidVSOut input) : SV_Target {
    float2 uv = input.uv;
    float4 acc = t_fluid_tex0.Sample(s_fluid_linear, uv) * 0.0222119f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 1.49896f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 1.49896f, 0.002f, 0.998f))) * 0.0442703f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 3.49758f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 3.49758f, 0.002f, 0.998f))) * 0.0436618f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 5.49619f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 5.49619f, 0.002f, 0.998f))) * 0.0425875f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 7.49481f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 7.49481f, 0.002f, 0.998f))) * 0.0410822f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 9.49342f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 9.49342f, 0.002f, 0.998f))) * 0.0391937f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 11.49204f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 11.49204f, 0.002f, 0.998f))) * 0.0369802f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 13.49065f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 13.49065f, 0.002f, 0.998f))) * 0.0345076f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 15.48927f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 15.48927f, 0.002f, 0.998f))) * 0.0318457f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 17.48788f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 17.48788f, 0.002f, 0.998f))) * 0.0290655f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 19.48650f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 19.48650f, 0.002f, 0.998f))) * 0.0262360f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 21.48512f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 21.48512f, 0.002f, 0.998f))) * 0.0234211f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 23.48373f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 23.48373f, 0.002f, 0.998f))) * 0.0206780f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 25.48235f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 25.48235f, 0.002f, 0.998f))) * 0.0180551f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 27.48096f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 27.48096f, 0.002f, 0.998f))) * 0.0155913f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 29.47958f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 29.47958f, 0.002f, 0.998f))) * 0.0133155f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 31.47820f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 31.47820f, 0.002f, 0.998f))) * 0.0112467f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 33.47682f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 33.47682f, 0.002f, 0.998f))) * 0.0093947f;
    acc += (t_fluid_tex0.Sample(s_fluid_linear, clamp(uv + blur_step * 35.47544f, 0.002f, 0.998f))
          + t_fluid_tex0.Sample(s_fluid_linear, clamp(uv - blur_step * 35.47544f, 0.002f, 0.998f))) * 0.0077612f;
    return float4(acc.rgb, 1.0f);
}

float linear_to_srgb_ch(float c) {
    float v = clamp(c, 0.0f, 1.0f);
    float hi = 1.055f * pow(max(v, 0.0001f), 1.0f / 2.4f) - 0.055f;
    return lerp(12.92f * v, hi, step(0.0031308f, v));
}

float3 oklab_to_linear_rgb(float3 lab) {
    float l_root = lab.x + 0.3963377774f * lab.y + 0.2158037573f * lab.z;
    float m_root = lab.x - 0.1055613458f * lab.y - 0.0638541728f * lab.z;
    float s_root = lab.x - 0.0894841775f * lab.y - 1.2914855480f * lab.z;
    float l = l_root * l_root * l_root;
    float m = m_root * m_root * m_root;
    float s = s_root * s_root * s_root;
    return float3(
         4.0767416621f * l - 3.3077115913f * m + 0.2309699292f * s,
        -1.2684380046f * l + 2.6097574011f * m - 0.3413193965f * s,
        -0.0041960863f * l - 0.7034186147f * m + 1.7076147010f * s
    );
}

float3 oklab_to_gamut_srgb(float3 lab) {
    float3 lin = oklab_to_linear_rgb(lab);
    float min_ch = min(lin.r, min(lin.g, lin.b));
    float max_ch = max(lin.r, max(lin.g, lin.b));
    float out_of_gamut = clamp(step(0.0001f, -min_ch) + step(1.0001f, max_ch), 0.0f, 1.0f);
    float lo = 0.0f;
    float hi = 1.0f;
    [unroll]
    for (int i = 0; i < 5; i++) {
        float mid = 0.5f * (lo + hi);
        float3 test_lin = oklab_to_linear_rgb(float3(lab.x, lab.yz * mid));
        float t_min = min(test_lin.r, min(test_lin.g, test_lin.b));
        float t_max = max(test_lin.r, max(test_lin.g, test_lin.b));
        float inside = step(-0.001f, t_min) * step(t_max, 1.001f);
        lo = lerp(lo, mid, inside);
        hi = lerp(mid, hi, inside);
    }
    float3 mapped_lin = oklab_to_linear_rgb(float3(lab.x, lab.yz * lo));
    float3 final_lin = lerp(lin, mapped_lin, out_of_gamut);
    return float3(
        linear_to_srgb_ch(final_lin.r),
        linear_to_srgb_ch(final_lin.g),
        linear_to_srgb_ch(final_lin.b)
    );
}

float interleaved_gradient_noise(float2 screen_pos) {
    return frac(52.9829189f * frac(dot(screen_pos, float2(0.06711056f, 0.00583715f))));
}

float3 screen_space_rgb_dither(float2 frag_coord) {
    float3 n = float3(
        interleaved_gradient_noise(frag_coord),
        interleaved_gradient_noise(frag_coord + float2(17.0f, 59.0f)),
        interleaved_gradient_noise(frag_coord + float2(71.0f, 23.0f))
    );
    return (n - 0.5f) * (1.8f / 255.0f);
}

float pick_corner_radius(float2 p, float4 radii) {
    if (p.x < 0.0f) {
        return p.y < 0.0f ? radii.x : radii.w;
    } else {
        return p.y < 0.0f ? radii.y : radii.z;
    }
}

float4 fluid_present_ps(FluidVSOut input) : SV_Target {
    float max_dim = max(view_phase_swell.x, view_phase_swell.y);
    float2 aspect_scale = view_phase_swell.xy / max(max_dim, 1.0f);
    float2 a_pos = (input.uv - 0.5f) * aspect_scale * 1.35f;
    float phase = view_phase_swell.z;
    float swell = view_phase_swell.w;

    float warp_amp = 0.085f + 0.028f * swell;
    float2 warped_uv = float2(
        input.uv.x
            + warp_amp * sin(a_pos.y * 3.4f + phase * 0.48f) * cos(a_pos.x * 2.1f - phase * 0.31f)
            + warp_amp * 0.55f * cos((a_pos.x + a_pos.y) * 4.2f - phase * 0.39f),
        input.uv.y
            + warp_amp * cos(a_pos.x * 3.2f - phase * 0.44f) * sin(a_pos.y * 2.3f + phase * 0.29f)
            + warp_amp * 0.55f * sin((a_pos.x - a_pos.y) * 3.9f + phase * 0.36f)
    );

    float4 encoded_lab = t_fluid_tex0.Sample(s_fluid_linear, clamp(warped_uv, 0.005f, 0.995f));
    float3 lab = float3(encoded_lab.r, encoded_lab.g - 0.5f, encoded_lab.b - 0.5f);

    float c = length(lab.yz);
    float safe_c = max(c, 0.0001f);
    float x = clamp((c * 1.24f) / 0.295f, 0.0f, 8.0f);
    float e2x = exp(-2.0f * x);
    float post_c = 0.295f * ((1.0f - e2x) / (1.0f + e2x));
    lab.yz *= lerp(1.0f, post_c / safe_c, step(0.004f, c));

    lab.x *= tone_params.w;

    float caust = sin(a_pos.x * 2.8f + a_pos.y * 2.2f + phase * 0.45f + cos(a_pos.y * 3.1f - phase * 0.35f));
    lab.x *= 1.0f + (0.038f + 0.018f * swell) * caust;

    float chroma = length(lab.yz);
    float dynamic_max_l = tone_params.y + tone_params.z * smoothstep(0.04f, 0.145f, chroma);
    float knee = dynamic_max_l - 0.06f;
    float excess = max(0.0f, lab.x - knee);
    lab.x = min(lab.x, knee) + 0.06f * (excess / (excess + 0.06f));
    lab.x = clamp(lab.x, tone_params.x, dynamic_max_l);

    float3 srgb = oklab_to_gamut_srgb(lab) + screen_space_rgb_dither(input.position.xy);

    float alpha = clamp(opacity_pad.x, 0.0f, 1.0f);
    if (any(corner_radii > 0.0f)) {
        float2 half_size = rect_px.zw * 0.5f;
        float2 center_to_pt = input.position.xy - (rect_px.xy + half_size);
        float r = clamp(pick_corner_radius(center_to_pt, corner_radii), 0.0f, min(half_size.x, half_size.y));
        float2 q = abs(center_to_pt) - half_size + r;
        float sdf = min(max(q.x, q.y), 0.0f) + length(max(q, float2(0.0f, 0.0f))) - r;
        alpha *= saturate(0.5f - sdf);
    }

    return float4(clamp(srgb, 0.0f, 1.0f), alpha);
}
