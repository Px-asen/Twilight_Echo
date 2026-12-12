// Welcome lettering ink. The group is painted as plain white coverage against a cleared
// area; this pass lays the multi-stop ramp over that coverage, adds a soft halo drawn from
// neighbouring coverage, a warm point of light at the nib, and a glint that crosses once the
// word is written. Everything composites premultiplied over the captured backdrop.
Texture2D before_ink : register(t0);
Texture2D with_ink : register(t1);
SamplerState linear_clamp : register(s0);

cbuffer LetteringInk : register(b0) {
    float4 viewport; // target width, target height, mode (1 clear, 2 composite), opacity
    float4 area;     // cleared rectangle in target pixels: x, y, width, height
    float4 box;      // ink box in target pixels: x, y, width, height
    float4 tip;      // nib x, y, strength, radius
    float4 sheen;    // centre across the box, half width, strength, slant
    float4 glow;     // halo strength, halo radius, whiteness of light, unused
    float4 stops[12];// rgb, position across the box
};

float3 ramp(float x) {
    float3 c = stops[0].rgb;
    [unroll] for (int i = 1; i < 12; i++) {
        float span = max(stops[i].w - stops[i - 1].w, 1e-4);
        c = lerp(c, stops[i].rgb, saturate((x - stops[i - 1].w) / span));
    }
    return c;
}

float coverage(float2 p) {
    float2 lo = area.xy;
    float2 hi = area.xy + area.zw;
    if (any(p < lo) || any(p > hi)) return 0.;
    return with_ink.SampleLevel(linear_clamp, p / viewport.xy, 0).a;
}

float4 lettering_ink_ps(float4 position : SV_Position) : SV_Target {
    if (viewport.z == 1.) return float4(0., 0., 0., 0.);
    float2 p = position.xy;
    float2 uv = p / viewport.xy;
    float4 under = before_ink.Sample(linear_clamp, uv);
    float a = with_ink.Sample(linear_clamp, uv).a;
    float2 local = (p - box.xy) / max(box.zw, 1.);
    // A slight lean keeps the ramp from reading as vertical bands.
    float3 ink = ramp(local.x + (local.y - .5) * .07);

    float lean = local.x - sheen.x + (local.y - .5) * sheen.w;
    float band = sheen.z * exp(-lean * lean / max(sheen.y * sheen.y, 1e-6));
    ink = lerp(ink, float3(1., 1., 1.), saturate(band));

    float halo = 0.;
    if (glow.x > 0.) {
        [unroll] for (int k = 0; k < 12; k++) {
            float angle = k * .5235988 + .2617994;
            float2 d = float2(cos(angle), sin(angle)) * glow.y;
            halo += coverage(p + d * .38);
            halo += coverage(p + d * .72) * .7;
            halo += coverage(p + d) * .4;
        }
        halo *= glow.x / 25.2;
    }
    float2 dt = p - tip.xy;
    float light = tip.z * exp(-dot(dt, dt) / max(tip.w * tip.w, 1.));
    ink = lerp(ink, float3(1., 1., 1.), saturate(light * .55));

    float opacity = viewport.w;
    float3 haloc = lerp(ramp(local.x), float3(1., 1., 1.), glow.z);
    float ha = saturate(halo + light * .5) * (1. - a) * opacity;
    float4 result = under * (1. - ha) + float4(haloc * ha, ha);
    float ia = a * opacity;
    return result * (1. - ia) + float4(ink * ia, ia);
}
