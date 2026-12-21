// Rhine Lab native optical archive. Material equations preserve the authored
// polymer/ivory/diffuser layering; the print remains an independent matte plane.
cbuffer ArchiveParams : register(b0) {
    column_major float4x4 view_projection;
    column_major float4x4 light_projection;
    column_major float4x4 inverse_projection;
    float4 camera_position;
    float4 background_color;
    float4 light_direction;
    float4 floor_color;
    float4 material_color;
    float4 physical; // roughness, transmission, thickness, ior
    float4 optical; // kind: 0 shell, 1 print, 2 floor; coat, daylight, detail
    float4 viewport; // scene width,height; present viewport width,height
    float4 region;
    float4 settings; // AO samples, DOF, focus distance, shadow texture size
    float4 selected_origin;
    float4 spot_position;
    float4 spot_target;
    float4 camera_forward;
    float4 row_column;
    float4 row_settings; // mode, strength, width, offset
    float4 row_options; // day gain, fill, detail blend, reserved
};
Texture2D<float4> cover_texture : register(t0);
Texture2D<float4> transmission_texture : register(t1);
Texture2D<float4> shadow_texture : register(t2);
Texture2D<float> depth_texture : register(t3);
Texture2D<float4> original_cover : register(t4);
Texture2D<float4> room_environment : register(t5);
Texture2D<float2> dfg_texture : register(t6);
Texture2D<float4> ltc_1 : register(t7);
Texture2D<float4> ltc_2 : register(t8);
SamplerState linear_sampler : register(s0);
struct VertexInput {
    float3 position : POSITION;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD0;
    float4 pose : INSTANCE0;
    float4 atlas : INSTANCE1;
    float4 orientation : INSTANCE2;
};
struct VertexOutput {
    float4 position : SV_Position;
    float3 world : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float2 uv : TEXCOORD2;
    float2 local : TEXCOORD3;
    float4 shadow : TEXCOORD4;
    float3 origin : TEXCOORD5;
};
VertexOutput transform_vertex(VertexInput v, float4x4 projection) {
    VertexOutput o;
    float s = sin(v.pose.w), c = cos(v.pose.w);
    float ys=sin(v.orientation.x),yc=cos(v.orientation.x);
    float3 localPosition=v.position;
    localPosition.y=0.175+(localPosition.y-0.175)*v.orientation.y;
    float3 p = float3(localPosition.x,c*localPosition.y-s*localPosition.z,s*localPosition.y+c*localPosition.z);
    p=float3(yc*p.x+ys*p.z,p.y,-ys*p.x+yc*p.z)+v.pose.xyz;
    o.world = p;
    o.origin=v.pose.xyz;
    o.position = mul(projection, float4(p,1));
    float3 localNormal=normalize(float3(v.normal.x,v.normal.y/max(v.orientation.y,0.001),v.normal.z));
    o.normal=float3(localNormal.x,c*localNormal.y-s*localNormal.z,s*localNormal.y+c*localNormal.z);
    o.normal=float3(yc*o.normal.x+ys*o.normal.z,o.normal.y,-ys*o.normal.x+yc*o.normal.z);
    o.uv = v.atlas.xy + v.uv*v.atlas.zw;
    o.local = v.position.xy;
    o.shadow = mul(light_projection,float4(p+o.normal*.035,1));
    return o;
}
VertexOutput rhine_mesh_vs(VertexInput v) {
    if (optical.x>2.5) {
        // PointsMaterial size=1.5 and sizeAttenuation=false. Its plane follows
        // the camera at renderedDistance+38, clipped against the real scene.
        VertexOutput o=(VertexOutput)0;
        float eye=selected_origin.w+38.;
        o.position=float4(v.position.xy+v.uv*1.5/viewport.xy,(300.-1500./eye)/295.,1.);
        return o;
    }
    return transform_vertex(v,view_projection);
}
VertexOutput rhine_shadow_vs(VertexInput v) { return transform_vertex(v,light_projection); }
float4 rhine_shadow_ps(VertexOutput i) : SV_Target {
    return float4(i.position.z,1,1,1);
}
float3 to_linear(float3 c) { return lerp(pow(max((c+.055)/1.055,0),2.4),c/12.92,step(c,.04045)); }
float3 to_srgb(float3 c) { return lerp(1.055*pow(max(c,0),1./2.4)-.055,c*12.92,step(c,.0031308)); }
float shadow_factor(float4 projected) {
    if(settings.w<1) return 1;
    float3 p=projected.xyz/projected.w;
    float2 uv=p.xy*float2(.5,-.5)+.5;
    if(any(uv<0)||any(uv>1)||p.z<0||p.z>1) return 1;
    float sum=0;
    [unroll] for(int y=-1;y<=1;y++) [unroll] for(int x=-1;x<=1;x++) {
        float d=shadow_texture.SampleLevel(linear_sampler,uv+float2(x,y)/settings.w,0).r;
        sum += p.z-.0003 <= d ? 1 : .68;
    }
    return sum/9.;
}
float3 aces(float3 color) {
    // Three ACESFilmicToneMapping, including the fitted color-space matrices.
    color*=camera_position.w/.6;
    color=mul(float3x3(.59719,.35458,.04823,.076,.90834,.01566,.02840,.13383,.83777),color);
    color=(color*(color+.0245786)-.000090537)/(color*(.983729*color+.432951)+.238081);
    color=mul(float3x3(1.60475,-.53108,-.07367,-.10208,1.10813,-.00605,-.00327,-.07276,1.07602),color);
    return saturate(color);
}
float4 output_color(float3 color) {return float4(to_srgb(aces(color)),1);}
// Three's PMREM CubeUV atlas, generated from the original RoomEnvironment at
// sigma .04. The texture preserves linear half floats and its original row order.
float cube_face(float3 direction) {
    float3 a=abs(direction);
    if(a.x>a.z) {if(a.x>a.y)return direction.x>0?0:3;return direction.y>0?1:4;}
    if(a.z>a.y)return direction.z>0?2:5;return direction.y>0?1:4;
}
float2 cube_uv(float3 d,float face) {
    float2 uv;
    if(face==0)uv=float2(d.z,d.y)/abs(d.x);
    else if(face==1)uv=float2(-d.x,-d.z)/abs(d.y);
    else if(face==2)uv=float2(-d.x,d.y)/abs(d.z);
    else if(face==3)uv=float2(-d.z,d.y)/abs(d.x);
    else if(face==4)uv=float2(-d.x,d.z)/abs(d.y);
    else uv=float2(d.x,d.y)/abs(d.z);
    return .5*(uv+1);
}
float3 cube_bilinear(float3 direction,float mip) {
    float face=cube_face(direction),filter=max(4-mip,0);
    mip=max(mip,4);float size=exp2(mip);
    float2 uv=cube_uv(direction,face)*(size-2)+1;
    if(face>2){uv.y+=size;face-=3;}
    uv.x+=face*size+filter*48;uv.y+=4*(256-size);
    return room_environment.SampleLevel(linear_sampler,uv/float2(768,1024),0).rgb;
}
float3 environment(float3 d,float roughness) {
    float mip;
    if(roughness>=.8)mip=(1-roughness)/.2-2;
    else if(roughness>=.4)mip=(.8-roughness)*3/.4-1;
    else if(roughness>=.305)mip=(.4-roughness)/.095+2;
    else if(roughness>=.21)mip=(.305-roughness)/.095+3;
    else mip=-2*log2(max(.0001,1.16*roughness));
    mip=clamp(mip,-2,8);
    return lerp(cube_bilinear(d,floor(mip)),cube_bilinear(d,ceil(mip)),frac(mip));
}
// Three.js transmission bicubic mip sampling (MIT, rhine_smaa.LICENSE.txt).
float4 cubic_weights(float a) {
    return float4((a*(a*(-a+3)-3)+1)/6.,(a*a*(3*a-6)+4)/6.,
        (a*(a*(-3*a+3)+3)+1)/6.,a*a*a/6.);
}
float3 transmission_bicubic(float2 uv, float level) {
    uint width,height,levels;
    transmission_texture.GetDimensions((uint)level,width,height,levels);
    float2 size=float2(width,height),p=uv*size+.5,cell=floor(p),f=frac(p);
    float4 x=cubic_weights(f.x),y=cubic_weights(f.y);
    float2 gx=float2(x.x+x.y,x.z+x.w),gy=float2(y.x+y.y,y.z+y.w);
    float2 hx=float2(-1+x.y/gx.x,1+x.w/gx.y),hy=float2(-1+y.y/gy.x,1+y.w/gy.y);
    return gy.x*(gx.x*transmission_texture.SampleLevel(linear_sampler,(cell+float2(hx.x,hy.x)-.5)/size,level).rgb
                +gx.y*transmission_texture.SampleLevel(linear_sampler,(cell+float2(hx.y,hy.x)-.5)/size,level).rgb)
         + gy.y*(gx.x*transmission_texture.SampleLevel(linear_sampler,(cell+float2(hx.x,hy.y)-.5)/size,level).rgb
                +gx.y*transmission_texture.SampleLevel(linear_sampler,(cell+float2(hx.y,hy.y)-.5)/size,level).rgb);
}
// Three physical direct light: correlated Smith visibility already includes
// the 1/(4 N.L N.V) term; irradiance supplies N.L exactly once.
float ggx(float3 n,float3 v,float3 l,float roughness,float f0) {
    float3 h=normalize(v+l);
    float nl=saturate(dot(n,l)),nv=max(.0001,saturate(dot(n,v))),nh=saturate(dot(n,h)),vh=saturate(dot(v,h));
    float a=roughness*roughness,a2=a*a;
    float d=nh*nh*(a2-1)+1;
    float visibility=.5/max(.000001,nl*sqrt(a2+(1-a2)*nv*nv)+nv*sqrt(a2+(1-a2)*nl*nl));
    return (f0+(1-f0)*pow(1-vh,5))*visibility*a2/(3.14159265*d*d)*nl;
}
// Pinned Three.js BRDF_GGX_Clearcoat uses its exponential Schlick fit.
// Keep this separate from the existing base BRDF while restoring the coat.
float clearcoat_fresnel(float cosine) {
    float fresnel=exp2((-5.55473*cosine-6.98316)*cosine);
    return .04*(1-fresnel)+fresnel;
}
float ggx_clearcoat(float3 n,float3 v,float3 l,float roughness) {
    float3 h=normalize(v+l);
    float nl=saturate(dot(n,l)),nv=saturate(dot(n,v)),nh=saturate(dot(n,h)),vh=saturate(dot(v,h));
    float a=roughness*roughness,a2=a*a;
    float d=nh*nh*(a2-1)+1;
    float visibility=.5/max(1e-6,nl*sqrt(a2+(1-a2)*nv*nv)+nv*sqrt(a2+(1-a2)*nl*nl));
    return clearcoat_fresnel(vh)*visibility*a2/(3.14159265*d*d)*nl;
}
float3 spot_color(float3 world,out float3 direction) {
    float3 delta=spot_position.xyz-world;direction=normalize(delta);
    float angle=dot(direction,normalize(spot_position.xyz-spot_target.xyz));
    float attenuation=smoothstep(cos(.32),cos(.32*(1-.95)),angle)/max(dot(delta,delta),.01);
    return to_linear(lerp(float3(.8588235,.9137255,1.),float3(1.,.890196,.698039),optical.z))*spot_position.w*attenuation;
}
// Original Three.js RectAreaLight LTC evaluation (MIT, rhine_environment/LICENSE.txt).
// The unchanged 64x64 tables come from the pinned Rhine 0.2.9 bundle.
float3 ltc_edge(float3 a,float3 b) {
    float x=dot(a,b), y=abs(x);
    float v=(.8543985+(.4965155+.0145206*y)*y)/(3.417594+(4.1616724+y)*y);
    return cross(a,b)*(x>0?v:.5*rsqrt(max(1-x*x,1e-7))-v);
}
float ltc_evaluate(float3 n,float3 v,float3 p,float3x3 inverseLtc,float3 corners[4]) {
    float3 lightNormal=cross(corners[1]-corners[0],corners[3]-corners[0]);
    if(dot(lightNormal,p-corners[0])<0) return 0;
    float3 tangent=v-n*dot(v,n);
    tangent=dot(tangent,tangent)>1e-10?normalize(tangent):normalize(cross(n,abs(n.y)<.99?float3(0,1,0):float3(1,0,0)));
    float3 bitangent=-cross(n,tangent);
    float3x3 basis=float3x3(tangent,bitangent,n);
    float3 vectors[4];
    [unroll] for(int j=0;j<4;j++) vectors[j]=normalize(mul(inverseLtc,mul(basis,corners[j]-p)));
    float3 sum=ltc_edge(vectors[0],vectors[1])+ltc_edge(vectors[1],vectors[2])+ltc_edge(vectors[2],vectors[3])+ltc_edge(vectors[3],vectors[0]);
    float len=length(sum);
    return max(0.,(len*len+sum.z)/(len+1.));
}
void area_light(float3 n,float3 v,float3 world,float roughness,float f0,out float3 diffuse,out float3 specular) {
    diffuse=0;specular=0;
    float factor=row_settings.x>.5&&row_settings.x<1.5?1.:row_settings.x>2.5?.3:0.;
    float intensity=lerp(24.,18.,optical.z)*row_settings.y*lerp(1.,row_options.x,optical.z)*factor*(1-row_options.z);
    if(intensity<=0) return;
    float3 center=row_column.xyz+float3(0,4.025,row_settings.w*.62+.44);
    float3 halfWidth=float3(19.5,0,0), halfHeight=normalize(float3(0,.44,-.75))*(.09*row_settings.z);
    float3 corners[4]={center+halfWidth-halfHeight,center-halfWidth-halfHeight,center-halfWidth+halfHeight,center+halfWidth+halfHeight};
    float2 uv=float2(roughness,sqrt(1-saturate(dot(n,v))))*(63./64.)+.5/64.;
    float4 t1=ltc_1.SampleLevel(linear_sampler,uv,0),t2=ltc_2.SampleLevel(linear_sampler,uv,0);
    float3x3 inverseLtc=float3x3(t1.x,0,t1.z,0,1,0,t1.y,0,t1.w);
    float3 lightColor=to_linear(lerp(float3(.8588235,.9137255,1.),float3(1.,.890196,.698039),optical.z))*intensity;
    diffuse=lightColor*ltc_evaluate(n,v,world,float3x3(1,0,0,0,1,0,0,0,1),corners);
    specular=lightColor*(f0*t2.x+(1-f0)*t2.y)*ltc_evaluate(n,v,world,inverseLtc,corners);
}
float4 rhine_mesh_ps(VertexOutput i) : SV_Target {
    if (optical.x>2.5) return float4(to_linear(float3(219.,234.,255.)/255.),.6);
    float3 n=normalize(i.normal), v=normalize(camera_position.xyz-i.world), l=normalize(light_direction.xyz);
    float3 h=normalize(v+l);
    float nl=saturate(dot(n,l)), nv=max(.001,dot(n,v)), nh=saturate(dot(n,h)), vh=saturate(dot(v,h));
    float shadow=shadow_factor(i.shadow);
    float sky=saturate(n.y*.5+.5);
    float3 ground=lerp(to_linear(float3(.33725,.43922,.54902)),to_linear(float3(.70588,.63137,.54902)),optical.z);
    float3 skyColor=lerp(to_linear(float3(.88627,.93333,1.)),to_linear(float3(1.,.98039,.96078)),optical.z);
    // MusicSelectionLighting.setTheme runs after the generic archive theme.
    float3 ambient=lerp(ground,skyColor,sky)*lerp(.21,.70,optical.z);
    float3 keyColor=to_linear(lerp(float3(.89804,.94118,1.),float3(1.,.96863,.92941),optical.z));
    float keyIntensity=lerp(.30,.38,optical.z);
    float3 fillDirection=normalize(float3(7,8,-10));
    float3 spotDirection;float3 spotColor=spot_color(i.world,spotDirection);
    float3 directIrradiance=keyColor*nl*shadow*keyIntensity+.045*saturate(dot(n,fillDirection))+spotColor*saturate(dot(n,spotDirection));
    float3 base=to_linear(material_color.rgb);
    float laneDistance=abs(i.origin.x-selected_origin.x);
    float coreLight=exp(-pow(laneDistance/3.2,4));
    float spillLight=exp(-pow(laneDistance/7.2,4));
    float rowDistance=(i.origin.z-selected_origin.z)/5.5;
    float rowLight=exp(-rowDistance*rowDistance);
    float hotLight=exp(-pow((i.origin.z-selected_origin.z)/1.1,2));
    float neighborLight=exp(-pow((i.origin.z-selected_origin.z)/2.4,2));
    float guidedLight=.58*coreLight*lerp(.12,1.,rowLight)+.42*spillLight*neighborLight;
    float laneLight=.58*coreLight+.42*spillLight;
    float row=(i.origin.z-row_column.z-row_settings.w*.62)/(.5*row_settings.z*.62);
    float lane=(i.origin.x-row_column.x)/27.;
    float rowField=exp(-.69314718*row*row)*exp(-pow(lane,6));
    float effectiveStrength=row_settings.y*lerp(1.,row_options.x,optical.z);
    float rowGain=row_settings.x>1.5?rowField*effectiveStrength:0.;
    float fillAmount=row_settings.x>1.5&&row_settings.x<2.5?row_options.y:0.;
    float3 color;
    if(optical.x>1.5) {
        // MeshStandardMaterial floor: diffuse and specular image-based light.
        float roughness=.95;
        float envIntensity=lerp(.16,.30,optical.z);
        float3 irradiance=environment(n,1.)*envIntensity;
        float3 reflection=normalize(lerp(reflect(-v,n),n,pow(roughness,4)));
        float3 radiance=environment(reflection,roughness)*envIntensity;
        float2 fab=dfg_texture.SampleLevel(linear_sampler,float2(roughness,nv),0);
        float singleScatter=.04*fab.x+fab.y;
        float ems=1-fab.x-fab.y;
        float averageF=.04+.96*.047619;
        float multiScatter=singleScatter*averageF/max(.001,1-ems*averageF)*ems;
        float3 directSpecular=keyColor*shadow*keyIntensity*ggx(n,v,l,roughness,.04)
            +.045*ggx(n,v,fillDirection,roughness,.04)
            +spotColor*ggx(n,v,spotDirection,roughness,.04);
        float3 areaDiffuse,areaSpecular;
        area_light(n,v,i.world,roughness,.04,areaDiffuse,areaSpecular);
        directSpecular+=areaSpecular;
        // LTC already integrates the Lambert factor; the common irradiance
        // path divides by PI below, so restore that factor for area diffuse.
        directIrradiance+=areaDiffuse*3.14159265;
        color=base*((1-singleScatter-multiScatter)*irradiance+(ambient+directIrradiance)/3.14159265)
            +radiance*singleScatter+irradiance*multiScatter+directSpecular;
    } else if(optical.x>.5) {
        float4 tex=cover_texture.Sample(linear_sampler,i.uv);
        float3 ink=to_linear(tex.rgb);
        if(optical.y>0){
            float4 art=original_cover.Sample(linear_sampler,i.uv);
            // Three's sRGB textures are decoded before alpha-weighted mixing.
            // Interpolating their encoded RGB darkens a partially revealed print.
            float printAlpha=lerp(tex.a,art.a,optical.y);
            ink=lerp(ink*tex.a,to_linear(art.rgb)*art.a,optical.y)/max(printAlpha,.00001);
            tex.a=printAlpha;
        }
        clip(tex.a-.025);
        float3 printDistance=(i.origin-selected_origin.xyz)/float3(6.,3.35,5.5);
        float printLight=exp(-dot(printDistance,printDistance));
        float printAmbient=lerp(.12,.94,optical.z);
        float exposure=lerp(printAmbient,1.,printLight);
        if(row_settings.x>.5) {
            float fieldAmbient=lerp(max(.08,printAmbient*.5),exposure,fillAmount);
            float fieldExposure=lerp(fieldAmbient,1.,saturate(effectiveStrength*rowField));
            float areaExposure=lerp(max(.08,printAmbient*.5),printAmbient,.25);
            exposure=lerp(row_settings.x<1.5?areaExposure:fieldExposure,exposure,row_options.z);
        }
        // Three 0.183.2 includes scene PMREM in Lambert indirect irradiance.
        // getIBLIrradiance contributes PI*environment and BRDF_Lambert divides by PI.
        float3 diffuseLight=(ambient+directIrradiance)/3.14159265+environment(n,1.)*lerp(.16,.30,optical.z);
        color=min(ink*diffuseLight,ink)*exposure;
    } else {
        // Three differentiates the view-space nonPerturbedNormal. The maximum
        // component of its derivative is not invariant under camera rotation.
        float3 forward=normalize(camera_forward.xyz);
        float3 right=normalize(cross(forward,float3(0,1,0)));
        float3 up=cross(right,forward);
        float3 viewNormal=float3(dot(n,right),dot(n,up),dot(n,-forward));
        float3 dxy=max(abs(ddx(viewNormal)),abs(ddy(viewNormal)));
        float geometryRoughness=max(max(dxy.x,dxy.y),dxy.z);
        float roughness=min(1.,max(.0525,physical.x)+geometryRoughness);
        float f0=pow((physical.w-1)/(physical.w+1),2);
        float3 directSpecular=keyColor*shadow*keyIntensity*ggx(n,v,l,roughness,f0)+.045*ggx(n,v,fillDirection,roughness,f0)+spotColor*ggx(n,v,spotDirection,roughness,f0);
        float3 areaDiffuse,areaSpecular;
        area_light(n,v,i.world,roughness,f0,areaDiffuse,areaSpecular);
        directIrradiance+=areaDiffuse*3.14159265;
        directSpecular+=areaSpecular;
        float envIntensity=lerp(.16,.30,optical.z);
        float3 irradiance=environment(n,1.)*envIntensity;
        float3 reflection=normalize(lerp(reflect(-v,n),n,pow(roughness,4)));
        float3 radiance=environment(reflection,roughness)*envIntensity;
        float2 fab=dfg_texture.SampleLevel(linear_sampler,float2(roughness,nv),0);
        float singleScatter=f0*fab.x+fab.y;
        float ems=1-fab.x-fab.y;
        float averageF=f0+(1-f0)*.047619;
        float multiScatter=singleScatter*averageF/max(.001,1-ems*averageF)*ems;
        float3 diffuse=base*(1-singleScatter-multiScatter)*irradiance+
            base*(ambient+directIrradiance)/3.14159265;
        float3 indirectSpecular=radiance*singleScatter+irradiance*multiScatter;
        float2 edge=abs(i.local-float2(.14,1.85))-1.49;
        float proximity=1-smoothstep(.015,.15,max(edge.x,edge.y));
        uint tw,th,levels;
        transmission_texture.GetDimensions(0,tw,th,levels);
        float lod=log2(float(tw))*roughness*saturate(physical.w*2-2);
        // Only the thin lid preserves the nearby print. Spine/tray retain the
        // full diffusion footprint authored for their material.
        if(optical.x>-.5) lod*=lerp(1.,.16,proximity);
        lod=clamp(lod,0.,max(0.,float(levels)-1.001));
        float3 ray=normalize(refract(-v,n,1./physical.w))*physical.z;
        float4 exit=mul(view_projection,float4(i.world+ray,1));
        float2 screen=exit.xy/exit.w*float2(.5,-.5)+.5;
        float3 transmitted=lerp(transmission_bicubic(screen,floor(lod)),transmission_bicubic(screen,ceil(lod)),frac(lod));
        float attenuationDistance=lerp(optical.x>-.5?5.:4.5,optical.x>-.5?3.8:2.,optical.z);
        // setTheme changes Frosted_Polymer and Ivory_Edges attenuation at
        // night; Optical_Diffuser retains its authored warm attenuation.
        float3 attenuationColor=float3(243.,233.,219.)/255.;
        if(optical.x>-1.5) attenuationColor=lerp(float3(220.,234.,253.)/255.,attenuationColor,optical.z);
        transmitted*=base*pow(max(to_linear(attenuationColor),0.),physical.z/attenuationDistance);
        color=lerp(diffuse,(1-singleScatter)*transmitted,physical.y)+indirectSpecular+directSpecular;
        float coatRoughness=min(1.,max(.0525,optical.x<-.5&&optical.x>-1.5?.2:.38)+geometryRoughness);
        float2 coatFab=dfg_texture.SampleLevel(linear_sampler,float2(coatRoughness,nv),0);
        float3 coat=environment(normalize(lerp(reflect(-v,n),n,pow(coatRoughness,4))),coatRoughness)*envIntensity*(.04*coatFab.x+coatFab.y);
        coat+=keyColor*shadow*keyIntensity*ggx_clearcoat(n,v,l,coatRoughness)
            +.045*ggx_clearcoat(n,v,fillDirection,coatRoughness)
            +spotColor*ggx_clearcoat(n,v,spotDirection,coatRoughness);
        float3 coatAreaDiffuse,coatAreaSpecular;
        area_light(n,v,i.world,coatRoughness,.04,coatAreaDiffuse,coatAreaSpecular);
        coat+=coatAreaSpecular;
        color=color*(1-optical.y*clearcoat_fresnel(saturate(dot(n,v))))+optical.y*coat;
        float edgeTransport=exp(-max(0.,i.local.x+1.998)*1.7);
        float topRim=exp(-max(0.,3.525-i.local.y)*24.);
        float panelHeight=saturate((i.local.y-.175)/3.35);
        float grazing=1-saturate(abs(dot(n,v)));
        bool spine=optical.x<-.5&&optical.x>-1.5;
        float3 scatterColor=to_linear(lerp(float3(.808,.898,1.),float3(1.,.859,.639),optical.z));
        float scatterStrength=lerp(.72,.12,optical.z);
        float edgeScatter=(spine?.30:.14)*edgeTransport+(spine?.016:.003);
        float ribbon=topRim*(.22+.78*edgeTransport)+(spine?.18:.035)*edgeTransport*grazing;
        float3 selectedColor=color*lerp(.96,1.04,guidedLight);
        if(optical.x>-1.5)selectedColor+=scatterColor*scatterStrength*(guidedLight*edgeScatter*lerp(1.,.62,panelHeight)+laneLight*hotLight*ribbon*.8);
        float panelScatter=(spine?.30:.12)*edgeTransport+(spine?.05:.025);
        float rimScatter=topRim*(.55+.45*edgeTransport)+(spine?.24:.07)*edgeTransport*grazing;
        if(row_settings.x>.5) {
            float shellAmbient=lerp(.56,lerp(.96,1.04,guidedLight),fillAmount);
            color*=lerp(shellAmbient,1.08,saturate(rowGain));
            if(optical.x>-1.5) color+=scatterColor*scatterStrength*rowGain*(panelScatter*lerp(1.,.78,panelHeight)+rimScatter*1.25)*(row_settings.x>2.5?.86:1.);
            color=lerp(color,selectedColor,row_options.z);
        } else color=selectedColor;
    }
    float distance=dot(i.world-camera_position.xyz,camera_forward.xyz);
    float fog_near=selected_origin.w+lerp(5-6*optical.w,10,optical.z);
    float fog_far=selected_origin.w+lerp(25-13*optical.w,40,optical.z);
    float fog=smoothstep(fog_near,fog_far,distance);
    // Keep the complete frame linear until OutputPass, including transmission.
    return float4(lerp(color,background_color.rgb,fog),1);
}
struct QuadOutput { float4 position:SV_Position; float2 uv:TEXCOORD0; };
QuadOutput rhine_quad_vs(uint id:SV_VertexID) {
    QuadOutput o;
    o.uv=float2(float(id&1u),.5*float(id&2u));
    float2 p=region.xy+o.uv*region.zw;
    o.position=float4(p/viewport.zw*float2(2,-2)+float2(-1,1),0,1);
    return o;
}
float linear_depth(float d) { return 1500./(300.-295.*d); }
float4 rhine_copy_ps(QuadOutput i):SV_Target { return cover_texture.SampleLevel(linear_sampler,i.uv,0); }
// Separable Lanczos3 in encoded RGBA, vertical first, matching imageops::resize.
// The second draw replaces the entire tile, including the transparent margin.
float4 rhine_cover_ps(QuadOutput i):SV_Target {
    bool vertical = optical.x > 0;
    int2 p = int2(i.position.xy - region.xy) - int2(material_color.xy);
    if (any(p < 0) || any(p >= int2(material_color.zw))) return 0;
    float lengthIn = vertical ? viewport.y : viewport.x;
    float ratio = lengthIn / (vertical ? material_color.w : material_color.z);
    float center = ((vertical ? p.y : p.x) + .5) * ratio - .5;
    float stretch = max(1., ratio);
    int first = max(0, (int)ceil(center - 3. * stretch));
    int last = min((int)lengthIn - 1, (int)floor(center + 3. * stretch));
    float4 sum = 0;
    float norm = 0;
    [loop] for (int k = first; k <= last; ++k) {
        float x = (k - center) * 3.14159265 / stretch;
        float weight = abs(x) < .0001 ? 1. : 3. * sin(x) * sin(x / 3.) / (x * x);
        int2 src = vertical ? int2(p.x, k) : int2(k, p.y);
        sum += cover_texture.Load(int3(src, 0)) * weight;
        norm += weight;
    }
    return sum / norm;
}
float4 rhine_ao_ps(QuadOutput i):SV_Target {
    float d=depth_texture.SampleLevel(linear_sampler,i.uv,0);
    float eye=linear_depth(d);
    float amount=1;
    if(d<.999999) {
        float occlusion=0;
        int count=(int)clamp(settings.x,0,64);
        [loop] for(int tap=0;tap<count;tap++) {
            float angle=tap*2.39996323;
            float radius=2+sqrt((tap+.5)/max(1,count))*18;
            float2 offset=float2(cos(angle),sin(angle))*radius/viewport.xy;
            float neighbor=linear_depth(depth_texture.SampleLevel(linear_sampler,i.uv+offset,0));
            float delta=eye-neighbor;
            occlusion+=smoothstep(.001,.015,delta)*(1-smoothstep(.035,.07,delta));
        }
        amount=1-.22*occlusion/max(1,count);
    }
    return float4(amount,amount,amount,1);
}
float4 rhine_present_ps(QuadOutput i):SV_Target {
    // Same 41-tap BokehShader kernel, aperture and aspect correction as the
    // source MusicBokehPass. All taps include AO because it precedes Bokeh.
    float eye=linear_depth(depth_texture.SampleLevel(linear_sampler,i.uv,0));
    float blur=clamp((settings.z-eye)*lerp(.0003,.0008,optical.w)*settings.y,-.011,.011);
    float2 scale=float2(1.,viewport.x/viewport.y)*blur;
    static const float2 ring[16]={float2(0,.4),float2(.15,.37),float2(.29,.29),float2(-.37,.15),
        float2(.4,0),float2(.37,-.15),float2(.29,-.29),float2(-.15,-.37),
        float2(0,-.4),float2(-.15,.37),float2(-.29,.29),float2(.37,.15),
        float2(-.4,0),float2(-.37,-.15),float2(-.29,-.29),float2(.15,-.37)};
    float3 sum=cover_texture.SampleLevel(linear_sampler,i.uv,0).rgb*shadow_texture.SampleLevel(linear_sampler,i.uv,0).r;
    if(abs(blur)<.00001) return output_color(sum);
    [unroll] for(int t=0;t<16;t++) {
        float2 uv=i.uv+ring[t]*scale;
        sum+=cover_texture.SampleLevel(linear_sampler,uv,0).rgb*shadow_texture.SampleLevel(linear_sampler,uv,0).r;
    }
    [unroll] for(int k=0;k<8;k++) {
        float2 uv9=i.uv+ring[k*2+1]*scale*.9;
        float2 uv7=i.uv+ring[k*2]*scale*.7;
        float2 uv4=i.uv+ring[k*2]*scale*.4;
        sum+=cover_texture.SampleLevel(linear_sampler,uv9,0).rgb*shadow_texture.SampleLevel(linear_sampler,uv9,0).r;
        sum+=cover_texture.SampleLevel(linear_sampler,uv7,0).rgb*shadow_texture.SampleLevel(linear_sampler,uv7,0).r;
        sum+=cover_texture.SampleLevel(linear_sampler,uv4,0).rgb*shadow_texture.SampleLevel(linear_sampler,uv4,0).r;
    }
    return output_color(sum/41.);
}
