cbuffer Ambient : register(b0) {
    float4 rect_px;
    float4 viewport_scale;
    float4 radii;
    float4 circle_a;
    float4 circle_b;
    float4 color_a;
    float4 color_b;
};
Texture2D<float4> profile_a : register(t0);
Texture2D<float4> profile_b : register(t1);
SamplerState linear_clamp : register(s0);

struct AmbientVertex { float4 position : SV_Position; };
AmbientVertex ambient_vs(uint id : SV_VertexID) {
    float2 unit = float2(float(id & 1u), float(id >> 1u));
    float2 p = rect_px.xy + unit * rect_px.zw;
    AmbientVertex o;
    o.position = float4(p / viewport_scale.xy * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
float circle_alpha(float2 p, float4 circle, float2 sample_value) {
    return (sample_value.x * 256.0 + sample_value.y) / 257.0;
}
float4 ambient_ps(AmbientVertex input) : SV_Target {
    float2 p = (input.position.xy - rect_px.xy) / viewport_scale.z;
    float da = length(p - circle_a.xy) / circle_a.z;
    float db = length(p - circle_b.xy) / circle_b.z;
    float a = circle_alpha(p, circle_a, profile_a.Sample(linear_clamp, float2(da, 0.5)).rg) * color_a.a;
    float b = circle_alpha(p, circle_b, profile_b.Sample(linear_clamp, float2(db, 0.5)).rg) * color_b.a;
    float alpha = b + a * (1 - b);
    float3 rgb = (color_b.rgb * b + color_a.rgb * a * (1 - b)) / max(alpha, 0.000001);
    float2 center_p = input.position.xy - rect_px.xy - rect_px.zw * 0.5;
    float radius = center_p.x < 0 ? (center_p.y < 0 ? radii.x : radii.w) : (center_p.y < 0 ? radii.y : radii.z);
    float2 q = abs(center_p) - rect_px.zw * 0.5 + radius;
    float sdf = min(max(q.x, q.y), 0) + length(max(q, 0)) - radius;
    return float4(rgb, alpha * saturate(0.5 - sdf));
}
