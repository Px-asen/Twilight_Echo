Texture2D before_lyrics : register(t0);
Texture2D with_lyrics : register(t1);
SamplerState linear_clamp : register(s0);
cbuffer LyricViewportMask : register(b0) {
    float4 viewport; // target width, target height, scroll top, scroll height
    float4 effect;   // x < 0: lyric edge mask; otherwise group opacity
};
float4 lyric_viewport_mask_ps(float4 position : SV_Position) : SV_Target {
    float p = saturate((position.y - viewport.z) / max(viewport.w, 1.));
    float edge = min(p, 1. - p);
    float alpha = edge < .06 ? edge * (.26 / .06)
        : edge < .18 ? .26 + (edge - .06) * (.74 / .12) : 1.;
    if (effect.x >= 0.) alpha = effect.x;
    float2 uv = position.xy / viewport.xy;
    if (effect.y == 1.) return float4(0.,0.,0.,0.);
    if (effect.y == 2.) {
        float4 foreground=with_lyrics.Sample(linear_clamp,uv)*alpha;
        return foreground+before_lyrics.Sample(linear_clamp,uv)*(1.-foreground.a);
    }
    // Both inputs are the same target's composited pixels. Interpolating here
    // applies the mask to the complete lyric group, including overlaps.
    return lerp(before_lyrics.Sample(linear_clamp, uv), with_lyrics.Sample(linear_clamp, uv), alpha);
}
