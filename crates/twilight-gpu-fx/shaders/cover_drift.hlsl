// Cover backdrop of the Apple Music style playing page (SM 4.1).
//
// Scene: four square copies of the cover (125/80/50/25% of the page width) turning over one
// another and pulled through two slow twists. The separable Gaussian between the scene and the
// present pass is `fluid_blur_ps` from fluid_backdrop.hlsl, which only knows about texels.

cbuffer DriftScene : register(b0) {
    float4 scene_params;       // x = page height / width, y = cover mix, zw = pad
    float4 copies[4];          // bottom up: centre xy and half side in page widths, turn in radians
    float4 twists[2];          // centre xy and radius in page widths, turn at the centre in radians
};

// The first four rows match `FluidPresentUniforms`, so `fluid_present_vs` places the quad.
cbuffer DriftPresent : register(b0) {
    float4 rect_px;
    float4 clip_px;
    float4 corner_radii;       // tl, tr, br, bl
    float4 view_size;          // viewport_w, viewport_h, zw = pad
    float4 grade;              // x = saturation, y = ceiling, z = knee, w = opacity
};

Texture2D<float4> t_tex0 : register(t0);
Texture2D<float4> t_tex1 : register(t1);
SamplerState s_linear    : register(s0);

struct DriftVSOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
};

float2 turn(float2 p, float angle) {
    float s = sin(angle);
    float c = cos(angle);
    return float2(p.x * c - p.y * s, p.x * s + p.y * c);
}

float2 twist(float2 p, float4 t) {
    float2 d = p - t.xy;
    float reach = saturate((t.z - length(d)) / max(t.z, 0.0001f));
    return t.xy + turn(d, t.w * reach * reach);
}

float4 cover_drift_scene_ps(DriftVSOut input) : SV_Target {
    float2 p = float2(input.uv.x, input.uv.y * scene_params.x);
    p = twist(twist(p, twists[0]), twists[1]);

    float3 before = float3(0.0f, 0.0f, 0.0f);
    float3 now = float3(0.0f, 0.0f, 0.0f);
    [unroll]
    for (int i = 0; i < 4; i++) {
        float2 local = turn(p - copies[i].xy, -copies[i].w) / (2.0f * copies[i].z);
        float2 edge = abs(local) - 0.5f;
        // The bottom copy always reaches the page edge; clamp sampling carries it past its own.
        float inside = i == 0 ? 1.0f : 1.0f - smoothstep(-0.02f, 0.02f, max(edge.x, edge.y));
        before = lerp(before, t_tex0.SampleLevel(s_linear, local + 0.5f, 0.0f).rgb, inside);
        now = lerp(now, t_tex1.SampleLevel(s_linear, local + 0.5f, 0.0f).rgb, inside);
    }
    return float4(lerp(before, now, saturate(scene_params.y)), 1.0f);
}

float gradient_noise(float2 p) {
    return frac(52.9829189f * frac(dot(p, float2(0.06711056f, 0.00583715f))));
}

float corner_radius(float2 p, float4 r) {
    return p.x < 0.0f ? (p.y < 0.0f ? r.x : r.w) : (p.y < 0.0f ? r.y : r.z);
}

float4 cover_drift_present_ps(DriftVSOut input) : SV_Target {
    float3 c = t_tex0.SampleLevel(s_linear, clamp(input.uv, 0.002f, 0.998f), 0.0f).rgb;
    float luma = dot(c, float3(0.2126f, 0.7152f, 0.0722f));
    // Blurring averages hues towards grey, so colour is pushed back before the page is dimmed
    // for the white text above it.
    c = max(lerp(luma.xxx, c, grade.x), 0.0f);
    c *= (grade.y / (luma + grade.z));

    float3 n = float3(
        gradient_noise(input.position.xy),
        gradient_noise(input.position.xy + float2(17.0f, 59.0f)),
        gradient_noise(input.position.xy + float2(71.0f, 23.0f))
    );
    c += (n - 0.5f) * (1.6f / 255.0f);

    float alpha = saturate(grade.w);
    if (any(corner_radii > 0.0f)) {
        float2 half_size = rect_px.zw * 0.5f;
        float2 p = input.position.xy - (rect_px.xy + half_size);
        float r = clamp(corner_radius(p, corner_radii), 0.0f, min(half_size.x, half_size.y));
        float2 q = abs(p) - half_size + r;
        alpha *= saturate(0.5f - (min(max(q.x, q.y), 0.0f) + length(max(q, 0.0f)) - r));
    }
    return float4(saturate(c), alpha);
}
