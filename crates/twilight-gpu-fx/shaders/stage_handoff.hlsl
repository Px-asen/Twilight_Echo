// Composite the already-painted instrument or cover as a single surface.
// The HUD and shell are drawn afterwards; the resting scene needs no copy.
Texture2D backdrop : register(t0);
SamplerState linear_clamp : register(s0);
cbuffer SwitchParams : register(b0) {
    float4 region;       // surface origin and size, physical pixels
    float4 effect;       // scale, vertical offset in pixels, opacity, unused
    float4 paper;        // playing-stage base color, opaque
    float4 viewport;     // inverse physical size
};
float4 stage_handoff_ps(float4 position : SV_Position) : SV_Target {
    float2 mid = region.xy + region.zw * .5;
    float2 src = mid + (position.xy - mid - float2(0, effect.y)) / effect.x;
    if (any(src < region.xy) || any(src >= region.xy + region.zw)) return paper;
    float4 layer = backdrop.Sample(linear_clamp, src * viewport.xy);
    return float4(lerp(paper.rgb, layer.rgb, effect.z), 1);
}