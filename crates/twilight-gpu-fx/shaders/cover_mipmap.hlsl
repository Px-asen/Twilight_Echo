cbuffer Cover : register(b0) {
    float4 clip_rect;
    float4 image_rect;
    float4 viewport_lod;
    float4 radii;
    float4 rotation;
};
Texture2D<float4> artwork : register(t0);
SamplerState linear_clamp : register(s0);
struct CoverVertex { float4 position : SV_Position; };
CoverVertex cover_mipmap_vs(uint id : SV_VertexID) {
    float2 unit = float2(float(id & 1u), float(id >> 1u));
    float2 p = clip_rect.xy + unit * clip_rect.zw;
    CoverVertex output;
    output.position = float4(p / viewport_lod.xy * float2(2, -2) + float2(-1, 1), 0, 1);
    return output;
}
float4 cover_mipmap_ps(CoverVertex input) : SV_Target {
    // Rotated sleeves pivot at their rasterized image center, not at the snapped
    // outer shadow surface's center. Ordinary axis-aligned crops keep their clip pivot.
    float2 center = rotation.y == 0 ? clip_rect.xy + clip_rect.zw * 0.5 : image_rect.xy + image_rect.zw * 0.5;
    float2 delta = input.position.xy - center;
    float2 p = float2(dot(delta, rotation.xy), dot(delta, float2(-rotation.y, rotation.x)));
    float2 uv = (center + p - image_rect.xy) / image_rect.zw;
    // contain/none leave the element's background visible outside the image.
    if (any(uv < 0.0) || any(uv > 1.0)) return 0.0;
    float4 color = artwork.SampleLevel(linear_clamp, uv, viewport_lod.z);
    // Mip levels contain premultiplied color; the shared scene blend expects straight alpha.
    color.rgb = color.a > 0.0 ? color.rgb / color.a : 0.0;
    float radius = p.x < 0 ? (p.y < 0 ? radii.x : radii.w) : (p.y < 0 ? radii.y : radii.z);
    float2 q = abs(p) - rotation.zw * 0.5 + radius;
    float sdf = min(max(q.x, q.y), 0) + length(max(q, 0)) - radius;
    color.a *= saturate(0.5 - sdf) * viewport_lod.w;
    return color;
}
