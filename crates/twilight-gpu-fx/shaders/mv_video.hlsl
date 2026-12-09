// Hardware MV Video Presentation & YUV NV12 -> RGB Shader (SM 4.1)

cbuffer MvVideoUniforms : register(b0) {
    float4 rect_px;        // x, y, width, height
    float4 clip_px;        // mask_x, mask_y, mask_w, mask_h
    float4 corner_radii;   // tl, tr, br, bl
    float4 uv_rect;        // origin.x, origin.y, size.x, size.y
    float4 video_box;      // fitted image box in element-relative coordinates
    float4 viewport_mode;  // vp_w, vp_h, mode (0=RGBA,1=NV12_BT709,2=NV12_BT601), video_opacity
    float4 scrim_rgba;     // r, g, b, a (mode scrim composited over video frame)
    float4 color_info;     // display primaries (0=709,1=SMPTE-C,2=EBU), full range
    float4 object_box;      // transformed CSS element; crop the object before zooming/translating
    float4 raster;          // optional intermediate presentation size (width/height)
};

Texture2D<float4> t_video_y  : register(t0);
Texture2D<float4> t_video_uv : register(t1);
SamplerState s_video_linear  : register(s0);

struct MvVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    nointerpolation uint mode : TEXCOORD1;
    float2 object_uv : TEXCOORD2;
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
    o.object_uv=(rel-object_box.xy)/object_box.zw;
    o.uv = (rel - video_box.xy) / video_box.zw;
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

float3 mv_linear(float3 v) {
    v = saturate(v);
    return lerp(v / 12.92f, pow((v + 0.055f) / 1.055f, 2.4f), step(0.04045f, v));
}
float3 mv_srgb(float3 v) {
    v = saturate(v);
    return lerp(v * 12.92f, 1.055f * pow(v, 1.0f / 2.4f) - 0.055f, step(0.0031308f, v));
}
// Equivalent to drawing the decoded image into the selected raster and bilinearly
// scaling it to the surface, without a second full-size GPU color target.
float4 read_plane(uint plane,float2 uv) {
    return plane==0u ? t_video_y.SampleLevel(s_video_linear,uv,0) : t_video_uv.SampleLevel(s_video_linear,uv,0);
}
float4 sample_raster(uint plane,float2 uv) {
    float4 sample=read_plane(plane,uv);
    if(raster.y>0.0f){
        float2 p=uv*raster.xy-0.5f;
        float2 a=(floor(p)+0.5f)/raster.xy;
        float2 d=1.0f/raster.xy;float2 f=frac(p);
        sample=lerp(lerp(read_plane(plane,a),read_plane(plane,a+float2(d.x,0)),f.x),
                    lerp(read_plane(plane,a+float2(0,d.y)),read_plane(plane,a+d),f.x),f.y);
    }
    return sample;
}
float4 mv_present_ps(MvVSOut input) : SV_Target {
    float4 video_color;
    float2 tex_uv = uv_rect.xy + saturate(input.uv) * uv_rect.zw;
    if (any(input.uv < 0.0f) || any(input.uv > 1.0f) || any(input.object_uv < 0.0f) || any(input.object_uv>1.0f)) {
        video_color = float4(0, 0, 0, 1); // cinema's opaque black pillar/letterbox
    } else if (input.mode == 0u) {
        video_color = sample_raster(0u,tex_uv);
    } else {
        float y = sample_raster(0u,tex_uv).r;
        float2 uv = sample_raster(1u,tex_uv).rg;
        float y_n = color_info.y > 0.5f ? y : (y - 16.0f / 255.0f) * (255.0f / 219.0f);
        float2 chroma = (uv - 128.0f / 255.0f) * (color_info.y > 0.5f ? 1.0f : 255.0f / 224.0f);
        float cb = chroma.x, cr = chroma.y;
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
        // D65 SMPTE-C or EBU -> desktop sRGB. Mixing encoded channels would
        // darken saturated SD movies even with the correct YCbCr matrix.
        if (color_info.x > 0.5f) {
            float3 v = mv_linear(rgb);
            rgb = mv_srgb(color_info.x < 1.5f ? float3(
                dot(v,float3(0.93954f,0.05018f,0.01028f)), dot(v,float3(0.01778f,0.96579f,0.01643f)), dot(v,float3(-0.00162f,-0.00437f,1.00599f))) :
                float3(dot(v,float3(1.04404f,-0.04404f,0.0f)),dot(v,float3(0.0f,1.0f,0.0f)),dot(v,float3(0.0f,0.01179f,0.98821f))));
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
