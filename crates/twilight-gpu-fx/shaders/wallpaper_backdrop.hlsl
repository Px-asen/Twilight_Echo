// Wallpaper Backdrop Shader: Cover fit, scale, position X/Y, brightness, dim & rounded clip (SM 4.1)

cbuffer WallpaperParams : register(b0) {
    float4 wp_rect_px;            // x, y, width, height in device px
    float4 wp_clip_px;            // mask_x, mask_y, mask_w, mask_h in device px
    float4 wp_viewport_and_img;   // vp_w, vp_h, img_w, img_h
    float4 wp_effect_params;      // brightness_mul, dim_factor, scale, corner_radius_px
    float4 wp_pos_and_opacity;    // pos_x_01, pos_y_01, opacity, pad
    float4 wp_fallback_rgba;      // fallback r, g, b, a
};

Texture2D<float4> t_wallpaper : register(t0);
SamplerState s_wallpaper      : register(s0);

struct WallpaperVSOut {
    float4 position : SV_Position;
    float2 local_px : TEXCOORD0;
};

WallpaperVSOut wallpaper_quad_vs(uint vertex_id : SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5f * float(vertex_id & 2u));
    float2 clip_min = max(wp_rect_px.xy, wp_clip_px.xy);
    float2 clip_max = min(wp_rect_px.xy + wp_rect_px.zw, wp_clip_px.xy + wp_clip_px.zw);
    float2 clip_size = max(clip_max - clip_min, float2(0.0f, 0.0f));
    float2 pos_px = clip_min + unit * clip_size;
    float2 vp = max(wp_viewport_and_img.xy, float2(1.0f, 1.0f));

    WallpaperVSOut o;
    o.position = float4((pos_px / vp) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
    o.local_px = pos_px - wp_rect_px.xy;
    return o;
}

float wallpaper_rounded_sdf(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return min(max(q.x, q.y), 0.0f) + length(max(q, float2(0.0f, 0.0f))) - radius;
}

float4 wallpaper_backdrop_ps(WallpaperVSOut input) : SV_Target {
    float2 rect_size = max(wp_rect_px.zw, float2(1.0f, 1.0f));
    float2 half_size = rect_size * 0.5f;
    float radius = clamp(wp_effect_params.w, 0.0f, min(half_size.x, half_size.y));
    float edge_aa = 1.0f;
    if (radius > 0.01f) {
        float d = wallpaper_rounded_sdf(input.local_px - half_size, half_size, radius);
        edge_aa = saturate(0.5f - d);
        if (edge_aa <= 0.001f) {
            return float4(0.0f, 0.0f, 0.0f, 0.0f);
        }
    }

    float2 img_size = max(wp_viewport_and_img.zw, float2(1.0f, 1.0f));
    float cover_scale = max(rect_size.x / img_size.x, rect_size.y / img_size.y);
    float2 base_size = img_size * cover_scale;
    float2 pos01 = saturate(wp_pos_and_opacity.xy);

    float2 base_uv = (input.local_px + (base_size - rect_size) * pos01) / max(base_size, float2(1.0f, 1.0f));
    float zoom = max(wp_effect_params.z, 1.0f);
    float2 sample_uv = (base_uv - pos01) / zoom + pos01;

    float4 tex = t_wallpaper.SampleLevel(s_wallpaper, clamp(sample_uv, 0.001f, 0.999f), 0);
    float3 composited = lerp(wp_fallback_rgba.rgb, tex.rgb, tex.a);
    float3 lit = min(composited * max(wp_effect_params.x, 0.0f), 1.0f);
    float3 dimmed = lit * saturate(1.0f - wp_effect_params.y);
    float out_alpha = saturate(wp_pos_and_opacity.z) * edge_aa;
    return float4(saturate(dimmed), out_alpha);
}
