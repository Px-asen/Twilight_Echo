// Hardware MV Video Presentation & YUV NV12 -> RGB Shader (SM 4.1)

cbuffer MvVideoUniforms : register(b0) {
    float4 rect_px;        // x, y, width, height
    float4 clip_px;        // mask_x, mask_y, mask_w, mask_h
    float4 corner_radii;   // tl, tr, br, bl
    float4 uv_rect;        // origin.x, origin.y, size.x, size.y
    float4 viewport_mode;  // vp_w, vp_h, mode (0=RGBA,1=NV12_BT709,2=NV12_BT601), video_opacity
    float4 scrim_rgba;     // r, g, b, a (mode scrim composited over video frame)
};

Texture2D<float4> t_video_y  : register(t0);
Texture2D<float4> t_video_uv : register(t1);
SamplerState s_video_linear  : register(s0);

struct MvVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    nointerpolation uint mode : TEXCOORD1;
};

MvVSOut mv_quad_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    float2 clip_min = max(rect_px.xy, clip_px.xy);
    float2 clip_max = min(rect_px.xy + rect_px.zw, clip_px.xy + clip_px.zw);
    float2 clip_size = max(clip_max - clip_min, float2(0.0f, 0.0f));
    float2 pos_px = clip_min + unit * clip_size;
    float2 vp = max(viewport_mode.xy, float2(1.0f, 1.0f));
    float2 rel = (pos_px - rect_px.xy) / max(rect_px.zw, float2(1.0f, 1.0f));

    MvVSOut o;
    o.position = float4((pos_px / vp) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    o.uv = uv_rect.xy + rel * uv_rect.zw;
    o.mode = uint(viewport_mode.z + 0.5f);
    return o;
}

float pick_corner_radius(float2 p, float4 radii) {
    if (p.x < 0.0f) {
        return p.y < 0.0f ? radii.x : radii.w;
    } else {
        return p.y < 0.0f ? radii.y : radii.z;
    }
}

float4 mv_present_ps(MvVSOut input) : SV_Target {
    float4 video_color;
    if (input.mode == 0u) {
        video_color = t_video_y.Sample(s_video_linear, clamp(input.uv, 0.001f, 0.999f));
    } else {
        float y = t_video_y.Sample(s_video_linear, clamp(input.uv, 0.001f, 0.999f)).r;
        float2 uv = t_video_uv.Sample(s_video_linear, clamp(input.uv, 0.001f, 0.999f)).rg;
        float y_n = (y - 16.0f / 255.0f) * (255.0f / 219.0f);
        float cb = (uv.x - 0.5f) * (255.0f / 224.0f);
        float cr = (uv.y - 0.5f) * (255.0f / 224.0f);
        float3 rgb;
        if (input.mode == 1u) {
            rgb = float3(
                y_n + 1.5748f * cr,
                y_n - 0.187324f * cb - 0.468124f * cr,
                y_n + 1.8556f * cb
            );
        } else {
            rgb = float3(
                y_n + 1.402f * cr,
                y_n - 0.344136f * cb - 0.714136f * cr,
                y_n + 1.772f * cb
            );
        }
        video_color = float4(saturate(rgb), 1.0f);
    }

    float video_opacity = clamp(viewport_mode.w, 0.0f, 1.0f) * video_color.a;
    float scrim_a = clamp(scrim_rgba.a, 0.0f, 1.0f);
    // Exact Porter-Duff source-over composition of scrim over semi-transparent video in straight alpha.
    float out_alpha = video_opacity + scrim_a - video_opacity * scrim_a;
    float3 premul_rgb = video_color.rgb * (video_opacity * (1.0f - scrim_a)) + scrim_rgba.rgb * scrim_a;
    float3 rgb = premul_rgb / max(out_alpha, 1e-4f);
    float alpha = out_alpha;

    if (any(corner_radii > 0.0f)) {
        float2 half_size = rect_px.zw * 0.5f;
        float2 center_to_pt = input.position.xy - (rect_px.xy + half_size);
        float r = clamp(pick_corner_radius(center_to_pt, corner_radii), 0.0f, min(half_size.x, half_size.y));
        float2 q = abs(center_to_pt) - half_size + r;
        float sdf = min(max(q.x, q.y), 0.0f) + length(max(q, float2(0.0f, 0.0f))) - r;
        alpha *= saturate(0.5f - sdf);
    }

    return float4(saturate(rgb), saturate(alpha));
}
