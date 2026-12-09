Texture2D native_plane : register(t0);
SamplerState linear_clamp : register(s0);
cbuffer PreviewParams : register(b0) {
    float4 inverse_x;
    float4 inverse_y;
    float4 inverse_z;
    float4 scene; // source width, height, opacity, outer clip radius
};
float4 appearance_preview_ps(float4 position : SV_Position) : SV_Target {
    float3 pixel=float3(position.xy,1);
    float denominator=dot(inverse_z.xyz,pixel);
    float2 local=float2(dot(inverse_x.xyz,pixel),dot(inverse_y.xyz,pixel))/denominator;
    float2 uv=local/scene.xy+0.5;
    if (any(uv<0) || any(uv>1)) discard;
    float4 color=native_plane.Sample(linear_clamp,uv);
    // GPUI readback is a composited (premultiplied) DX target; this pass blends straight alpha.
    if (color.a <= 0.) discard;
    color.rgb=saturate(color.rgb/color.a);
    color.a*=scene.z;
    if (scene.w > 0.) {
        float radius=min(scene.w,min(scene.x,scene.y)*0.5);
        float2 corner=abs(local)-(scene.xy*0.5-radius);
        float distance=length(max(corner,0.))+min(max(corner.x,corner.y),0.)-radius;
        color.a*=saturate(0.5-distance/max(fwidth(distance),0.0001));
    }
    return color;
}
