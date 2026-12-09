// The first two vectors also feed the shared ambient vertex shader.
cbuffer Welcome : register(b0) {
    float4 rect_px;
    float4 view;                       // target px, device scale
    float4 base, accent, pink, cyan;
    float4 blobs[3];                   // center, sampled profile extent, opacity
    float4 halo;                       // center, radius, rotation in radians
    float4 ring;                       // center, inner and outer border radii
    float4 detail;                     // ring scale, ring opacity, dark, grain opacity
    float4 backdrop;                   // oversized box: left, top, width, height
};
Texture2D<float4> profiles : register(t0);
Texture2D<float4> grain : register(t1);
SamplerState clamp_linear : register(s0);
static const float TAU=6.28318530718;
float ring_ink(float d, float r,float stroke,float dpi) {
    return saturate(0.5+(stroke*.5-abs(d-(r-stroke*.5)))*dpi);
}
float4 welcome_sky_ps(float4 position:SV_Position):SV_Target {
    float2 p=(position.xy-rect_px.xy)/view.z;
    float2 map=(p-backdrop.xy)/backdrop.zw;
    float3 rgb=base.rgb;
    float da=length(p-blobs[0].xy)/blobs[0].z, db=length(p-blobs[1].xy)/blobs[1].z, dc=length(p-blobs[2].xy)/blobs[2].z;
    rgb=lerp(rgb,accent.rgb,blobs[0].w*profiles.Sample(clamp_linear,float2(da,.5)).r);
    rgb=lerp(rgb,pink.rgb,blobs[1].w*profiles.Sample(clamp_linear,float2(db,.5)).g);
    rgb=lerp(rgb,cyan.rgb,blobs[2].w*profiles.Sample(clamp_linear,float2(dc,.5)).b);
    float2 delta=p-halo.xy;
    float turn=frac((atan2(delta.x,-delta.y)-halo.w)/TAU+1.);
    float a=saturate(1.-turn/.30)+saturate((turn-.74)/.26);
    float c=saturate(1.-abs(turn-.52)/.22);
    float inside=saturate(.5+(halo.z-length(delta))*view.z);
    // Adjacent transparent conic stops have zero premultiplied color.
    rgb=lerp(rgb,accent.rgb,inside*a*.07);
    rgb=lerp(rgb,cyan.rgb,inside*c*cyan.a);
    float d=length(p-ring.xy);
    rgb=lerp(rgb,accent.rgb,detail.y*.14*ring_ink(d,ring.z,detail.x,view.z));
    rgb=lerp(rgb,accent.rgb,detail.y*.07*ring_ink(d,ring.w,detail.x,view.z));
    float4 noise=grain.Sample(clamp_linear,frac((p-backdrop.xy)/140.0));
    rgb=lerp(rgb,noise.rgb,detail.w*noise.a);
    float v=length((map-float2(.5,.42))/float2(1.2,.9));
    float from=detail.z>.5?.52:.58;
    rgb=lerp(rgb,detail.z>.5?float3(0.,0.,0.):float3(15./255.,23./255.,42./255.),saturate((v-from)/(1.-from))*(detail.z>.5?.32:.05));
    return float4(rgb,1.);
}
