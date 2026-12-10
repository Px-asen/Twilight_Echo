// Three.js SMAA 1x Medium port (v2.8), MIT; see rhine_smaa.LICENSE.txt.
// Inputs from the original WebGL equations use an upward V axis.
#include "rhine.hlsl"
#define resolution (1./viewport.xy)
#define SMAA_THRESHOLD 0.1
#define SMAA_MAX_SEARCH_STEPS 8
#define SMAA_AREATEX_MAX_DISTANCE 16
#define SMAA_AREATEX_PIXEL_SIZE (1./float2(160.,560.))
#define SMAA_AREATEX_SUBTEX_SIZE (1./7.)
SamplerState point_sampler:register(s1);
float4 scene_sample(Texture2D<float4> t,float2 uv){return t.SampleLevel(linear_sampler,float2(uv.x,1.-uv.y),0);}
float4 area_sample(Texture2D<float4> t,float2 uv){return t.SampleLevel(linear_sampler,uv,0);}
float4 search_sample(Texture2D<float4> t,float2 uv){return t.SampleLevel(point_sampler,uv,0);}


		

		
		

		float4 SMAAColorEdgeDetectionPS( float2 texcoord, float4 offset[3], Texture2D<float4> colorTex ) {
			float2 threshold = float2( SMAA_THRESHOLD, SMAA_THRESHOLD );

			// Calculate color deltas:
			float4 delta;
			float3 C = scene_sample(colorTex,texcoord).rgb;

			float3 Cleft = scene_sample(colorTex,offset[0].xy).rgb;
			float3 t = abs( C - Cleft );
			delta.x = max( max( t.r, t.g ), t.b );

			float3 Ctop = scene_sample(colorTex,offset[0].zw).rgb;
			t = abs( C - Ctop );
			delta.y = max( max( t.r, t.g ), t.b );

			// We do the usual threshold:
			float2 edges = step( threshold, delta.xy );

			// Then discard if there is no edge:
			if ( dot( edges, float2( 1.0, 1.0 ) ) == 0.0 )
				discard;

			// Calculate right and bottom deltas:
			float3 Cright = scene_sample(colorTex,offset[1].xy).rgb;
			t = abs( C - Cright );
			delta.z = max( max( t.r, t.g ), t.b );

			float3 Cbottom  = scene_sample(colorTex,offset[1].zw).rgb;
			t = abs( C - Cbottom );
			delta.w = max( max( t.r, t.g ), t.b );

			// Calculate the maximum delta in the direct neighborhood:
			float maxDelta = max( max( max( delta.x, delta.y ), delta.z ), delta.w );

			// Calculate left-left and top-top deltas:
			float3 Cleftleft  = scene_sample(colorTex,offset[2].xy).rgb;
			t = abs( C - Cleftleft );
			delta.z = max( max( t.r, t.g ), t.b );

			float3 Ctoptop = scene_sample(colorTex,offset[2].zw).rgb;
			t = abs( C - Ctoptop );
			delta.w = max( max( t.r, t.g ), t.b );

			// Calculate the final maximum delta:
			maxDelta = max( max( maxDelta, delta.z ), delta.w );

			// Local contrast adaptation in action:
			edges.xy *= step( 0.5 * maxDelta, delta.xy );

			return float4( edges, 0.0, 0.0 );
		}

		


		#define SMAASampleLevelZeroOffset(tex,coord,offset) scene_sample(tex,coord+float2(offset)*resolution)

		
		
		
		

		
		
		

		

		float SMAASearchLength( Texture2D<float4> searchTex, float2 e, float bias, float scale ) {
			// Not required if searchTex accesses are set to point:
			// float2 SEARCH_TEX_PIXEL_SIZE = 1.0 / float2(66.0, 33.0);
			// e = float2(bias, 0.0) + 0.5 * SEARCH_TEX_PIXEL_SIZE +
			//     e * float2(scale, 1.0) * float2(64.0, 32.0) * SEARCH_TEX_PIXEL_SIZE;
			e.r = bias + e.r * scale;
			return 255.0 * search_sample(searchTex,e).r;
		}

		float SMAASearchXLeft( Texture2D<float4> edgesTex, Texture2D<float4> searchTex, float2 texcoord, float end ) {
			/**
				* @PSEUDO_GATHER4
				* This texcoord has been offset by (-0.25, -0.125) in the vertex shader to
				* sample between edge, thus fetching four edges in a row.
				* Sampling with different offsets in each direction allows to disambiguate
				* which edges are active from the four fetched ones.
				*/
			float2 e = float2( 0.0, 1.0 );

			for ( int i = 0; i < SMAA_MAX_SEARCH_STEPS; i ++ ) { // WebGL port note: Changed while to for
				e = scene_sample(edgesTex,texcoord).rg;
				texcoord -= float2( 2.0, 0.0 ) * resolution;
				if ( ! ( texcoord.x > end && e.g > 0.8281 && e.r == 0.0 ) ) break;
			}

			// We correct the previous (-0.25, -0.125) offset we applied:
			texcoord.x += 0.25 * resolution.x;

			// The searches are bias by 1, so adjust the coords accordingly:
			texcoord.x += resolution.x;

			// Disambiguate the length added by the last step:
			texcoord.x += 2.0 * resolution.x; // Undo last step
			texcoord.x -= resolution.x * SMAASearchLength(searchTex, e, 0.0, 0.5);

			return texcoord.x;
		}

		float SMAASearchXRight( Texture2D<float4> edgesTex, Texture2D<float4> searchTex, float2 texcoord, float end ) {
			float2 e = float2( 0.0, 1.0 );

			for ( int i = 0; i < SMAA_MAX_SEARCH_STEPS; i ++ ) { // WebGL port note: Changed while to for
				e = scene_sample(edgesTex,texcoord).rg;
				texcoord += float2( 2.0, 0.0 ) * resolution;
				if ( ! ( texcoord.x < end && e.g > 0.8281 && e.r == 0.0 ) ) break;
			}

			texcoord.x -= 0.25 * resolution.x;
			texcoord.x -= resolution.x;
			texcoord.x -= 2.0 * resolution.x;
			texcoord.x += resolution.x * SMAASearchLength( searchTex, e, 0.5, 0.5 );

			return texcoord.x;
		}

		float SMAASearchYUp( Texture2D<float4> edgesTex, Texture2D<float4> searchTex, float2 texcoord, float end ) {
			float2 e = float2( 1.0, 0.0 );

			for ( int i = 0; i < SMAA_MAX_SEARCH_STEPS; i ++ ) { // WebGL port note: Changed while to for
				e = scene_sample(edgesTex,texcoord).rg;
				texcoord += float2( 0.0, 2.0 ) * resolution; // WebGL port note: Changed sign
				if ( ! ( texcoord.y > end && e.r > 0.8281 && e.g == 0.0 ) ) break;
			}

			texcoord.y -= 0.25 * resolution.y; // WebGL port note: Changed sign
			texcoord.y -= resolution.y; // WebGL port note: Changed sign
			texcoord.y -= 2.0 * resolution.y; // WebGL port note: Changed sign
			texcoord.y += resolution.y * SMAASearchLength( searchTex, e.gr, 0.0, 0.5 ); // WebGL port note: Changed sign

			return texcoord.y;
		}

		float SMAASearchYDown( Texture2D<float4> edgesTex, Texture2D<float4> searchTex, float2 texcoord, float end ) {
			float2 e = float2( 1.0, 0.0 );

			for ( int i = 0; i < SMAA_MAX_SEARCH_STEPS; i ++ ) { // WebGL port note: Changed while to for
				e = scene_sample(edgesTex,texcoord).rg;
				texcoord -= float2( 0.0, 2.0 ) * resolution; // WebGL port note: Changed sign
				if ( ! ( texcoord.y < end && e.r > 0.8281 && e.g == 0.0 ) ) break;
			}

			texcoord.y += 0.25 * resolution.y; // WebGL port note: Changed sign
			texcoord.y += resolution.y; // WebGL port note: Changed sign
			texcoord.y += 2.0 * resolution.y; // WebGL port note: Changed sign
			texcoord.y -= resolution.y * SMAASearchLength( searchTex, e.gr, 0.5, 0.5 ); // WebGL port note: Changed sign

			return texcoord.y;
		}

		float2 SMAAArea( Texture2D<float4> areaTex, float2 dist, float e1, float e2, float offset ) {
			// Rounding prevents precision errors of bilinear filtering:
			float2 texcoord = float( SMAA_AREATEX_MAX_DISTANCE ) * round( 4.0 * float2( e1, e2 ) ) + dist;

			// We do a scale and bias for mapping to texel space:
			texcoord = SMAA_AREATEX_PIXEL_SIZE * texcoord + ( 0.5 * SMAA_AREATEX_PIXEL_SIZE );

			// Move to proper place, according to the subpixel offset:
			texcoord.y += SMAA_AREATEX_SUBTEX_SIZE * offset;

			return area_sample(areaTex,texcoord).rg;
		}

		float4 SMAABlendingWeightCalculationPS( float2 texcoord, float2 pixcoord, float4 offset[ 3 ], Texture2D<float4> edgesTex, Texture2D<float4> areaTex, Texture2D<float4> searchTex, int4 subsampleIndices ) {
			float4 weights = float4( 0.0, 0.0, 0.0, 0.0 );

			float2 e = scene_sample(edgesTex,texcoord).rg;

			if ( e.g > 0.0 ) { // Edge at north
				float2 d;

				// Find the distance to the left:
				float2 coords;
				coords.x = SMAASearchXLeft( edgesTex, searchTex, offset[ 0 ].xy, offset[ 2 ].x );
				coords.y = offset[ 1 ].y; // offset[1].y = texcoord.y - 0.25 * resolution.y (@CROSSING_OFFSET)
				d.x = coords.x;

				// Now fetch the left crossing edges, two at a time using bilinear
				// filtering. Sampling at -0.25 (see @CROSSING_OFFSET) enables to
				// discern what value each edge has:
				float e1 = scene_sample(edgesTex,coords).r;

				// Find the distance to the right:
				coords.x = SMAASearchXRight( edgesTex, searchTex, offset[ 0 ].zw, offset[ 2 ].y );
				d.y = coords.x;

				// We want the distances to be in pixel units (doing this here allow to
				// better interleave arithmetic and memory accesses):
				d = d / resolution.x - pixcoord.x;

				// SMAAArea below needs a sqrt, as the areas texture is compressed
				// quadratically:
				float2 sqrt_d = sqrt( abs( d ) );

				// Fetch the right crossing edges:
				coords.y -= 1.0 * resolution.y; // WebGL port note: Added
				float e2 = SMAASampleLevelZeroOffset( edgesTex, coords, int2( 1, 0 ) ).r;

				// Ok, we know how this pattern looks like, now it is time for getting
				// the actual area:
				weights.rg = SMAAArea( areaTex, sqrt_d, e1, e2, float( subsampleIndices.y ) );
			}

			if ( e.r > 0.0 ) { // Edge at west
				float2 d;

				// Find the distance to the top:
				float2 coords;

				coords.y = SMAASearchYUp( edgesTex, searchTex, offset[ 1 ].xy, offset[ 2 ].z );
				coords.x = offset[ 0 ].x; // offset[1].x = texcoord.x - 0.25 * resolution.x;
				d.x = coords.y;

				// Fetch the top crossing edges:
				float e1 = scene_sample(edgesTex,coords).g;

				// Find the distance to the bottom:
				coords.y = SMAASearchYDown( edgesTex, searchTex, offset[ 1 ].zw, offset[ 2 ].w );
				d.y = coords.y;

				// We want the distances to be in pixel units:
				d = d / resolution.y - pixcoord.y;

				// SMAAArea below needs a sqrt, as the areas texture is compressed
				// quadratically:
				float2 sqrt_d = sqrt( abs( d ) );

				// Fetch the bottom crossing edges:
				coords.y -= 1.0 * resolution.y; // WebGL port note: Added
				float e2 = SMAASampleLevelZeroOffset( edgesTex, coords, int2( 0, 1 ) ).g;

				// Get the area for this direction:
				weights.ba = SMAAArea( areaTex, sqrt_d, e1, e2, float( subsampleIndices.x ) );
			}

			return weights;
		}

		


		
		
		

		
		

		float4 SMAANeighborhoodBlendingPS( float2 texcoord, float4 offset[ 2 ], Texture2D<float4> colorTex, Texture2D<float4> blendTex ) {
			// Fetch the blending weights for current pixel:
			float4 a;
			a.xz = scene_sample(blendTex,texcoord).xz;
			a.y = scene_sample(blendTex,offset[ 1 ].zw).g;
			a.w = scene_sample(blendTex,offset[ 1 ].xy).a;

			// Is there any blending weight with a value greater than 0.0?
			if ( dot(a, float4( 1.0, 1.0, 1.0, 1.0 )) < 1e-5 ) {
				return scene_sample(colorTex,texcoord);
			} else {
				// Up to 4 lines can be crossing a pixel (one through each edge). We
				// favor blending by choosing the line with the maximum weight for each
				// direction:
				float2 direction;
				direction.x = a.a > a.b ? a.a : -a.b; // left vs. right
				direction.y = a.g > a.r ? -a.g : a.r; // top vs. bottom // WebGL port note: Changed signs

				// Then we go in the direction that has the maximum weight:
				if ( abs( direction.x ) > abs( direction.y )) { // horizontal vs. vertical
					direction.y = 0.0;
				} else {
					direction.x = 0.0;
				}

				// Fetch the opposite color and lerp by hand:
				float4 C = scene_sample(colorTex,texcoord);
				texcoord += sign(direction) * resolution;
				float4 Cop = scene_sample(colorTex,texcoord);
				float s = abs( direction.x ) > abs( direction.y ) ? abs( direction.x ) : abs( direction.y );

				// WebGL port note: Added gamma correction
				C.xyz = pow(max(C.xyz,0), float3(2.2,2.2,2.2));
				Cop.xyz = pow(max(Cop.xyz,0), float3(2.2,2.2,2.2));
				float4 mixed = lerp(C, Cop, s);
				mixed.xyz = pow(max(mixed.xyz,0), float3(1.0/2.2,1.0/2.2,1.0/2.2));

				return mixed;
			}
		}

		
float4 rhine_smaa_edges_ps(QuadOutput i):SV_Target {
 float2 uv=float2(i.uv.x,1.-i.uv.y);float4 offset[3];
 offset[0]=uv.xyxy+resolution.xyxy*float4(-1,0,0,1);
 offset[1]=uv.xyxy+resolution.xyxy*float4(1,0,0,-1);
 offset[2]=uv.xyxy+resolution.xyxy*float4(-2,0,0,2);
 return SMAAColorEdgeDetectionPS(uv,offset,cover_texture);
}
float4 rhine_smaa_weights_ps(QuadOutput i):SV_Target {
 float2 uv=float2(i.uv.x,1.-i.uv.y);float4 offset[3];
 offset[0]=uv.xyxy+resolution.xyxy*float4(-.25,.125,1.25,.125);
 offset[1]=uv.xyxy+resolution.xyxy*float4(-.125,.25,-.125,-1.25);
 offset[2]=float4(offset[0].xz,offset[1].yw)+float4(-2,2,-2,2)*resolution.xxyy*SMAA_MAX_SEARCH_STEPS;
 return SMAABlendingWeightCalculationPS(uv,uv/resolution,offset,cover_texture,transmission_texture,shadow_texture,int4(0,0,0,0));
}
float4 rhine_smaa_blend_ps(QuadOutput i):SV_Target {
 float2 uv=float2(i.uv.x,1.-i.uv.y);float4 offset[2];
 offset[0]=uv.xyxy+resolution.xyxy*float4(-1,0,0,1);
 offset[1]=uv.xyxy+resolution.xyxy*float4(1,0,0,-1);
 return SMAANeighborhoodBlendingPS(uv,offset,cover_texture,transmission_texture);
}
