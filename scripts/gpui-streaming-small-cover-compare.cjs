'use strict'
// Compare the ink inside the exposed front sleeve, not its shadows or the other two
// sleeves behind it. Both probes use the same scale and viewport: compare the actual
// screen pixels, retaining the old layout-normalized score as a diagnostic.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{PNG}=require('pngjs')
const [source,candidate]=process.argv.slice(2,4).map(v=>path.resolve(v))
const read=(dir,file)=>JSON.parse(fs.readFileSync(path.join(dir,file),'utf8'))
const image=(dir,name)=>PNG.sync.read(fs.readFileSync(path.join(dir,name+'.png')))
const mean=(a)=>a.reduce((s,v)=>s+v,0)/Math.max(1,a.length)
const sample=(im,x,y,ch)=>{
  x-=.5;y-=.5
  const i=Math.floor(x),j=Math.floor(y),tx=x-i,ty=y-j
  assert(i>=0&&j>=0&&i+1<im.width&&j+1<im.height,'sample outside framebuffer')
  const px=(i,j)=>im.data[(j*im.width+i)*4+ch]
  return (1-ty)*((1-tx)*px(i,j)+tx*px(i+1,j))+ty*((1-tx)*px(i,j+1)+tx*px(i+1,j+1))
}
function pose(box,angle,rotated){
 const c=Math.cos(angle),s=Math.sin(angle)
 return {center:[box[0]+box[2]/2,box[1]+box[3]/2],side:rotated?box[2]/(Math.abs(c)+Math.abs(s)):box[2]-2,c,s}
}
function point(p,u,v){let x=(u-.5)*p.side,y=(v-.5)*p.side;return [p.center[0]+x*p.c-y*p.s,p.center[1]+x*p.s+y*p.c]}
function compare(a,b,sourcePoint,targetPoint){
 let d=0,n=0,signal=[255,0]
 for(let j=0;j<32;j++)for(let i=0;i<56;i++){
  const u=.12+(i+.5)/56*.76,v=.60+(j+.5)/32*.28
  const pa=sourcePoint(u,v),pb=targetPoint(u,v)
  for(let k=0;k<3;k++){const ac=sample(a,...pa,k);d+=Math.abs(ac-sample(b,...pb,k));if(k===0){signal[0]=Math.min(signal[0],ac);signal[1]=Math.max(signal[1],ac)}n++}
 }
 assert(signal[1]-signal[0]>5,'reference patch does not contain cover lines')
 return +(d/n).toFixed(3)
}
const states=[]
for(const width of ['1180','920','760','640','560','1180-dark']){
 for(const stage of ['home','detail']){
  const name='visual-'+stage+'-'+width,{marks,source:{nodes}}=read(candidate,name+'-receipt.json')
  const a=image(source,name),b=image(candidate,name)
  assert.equal(a.width,b.width); assert.equal(a.height,b.height)
  if(stage==='home'){
   if(width==='560'){assert(!nodes['.music-artwork img'].length&&!marks['streaming-artwork-0']);continue}
   const art=nodes['.music-artwork img'][0]
   assert(art.src.startsWith('data:image/png;base64,'))
   const src=PNG.sync.read(Buffer.from(art.src.split(',')[1],'base64'));assert.equal(src.width,640)
   const p=pose(art.rect,-8*Math.PI/180,true),q=pose(marks['streaming-artwork-0'][0],-8*Math.PI/180,false)
   const centerDelta=p.center.map((x,i)=>q.center[i]-x)
   // q is the layout border box, not the composited raster origin. Reprojecting
   // both screenshots around different q can penalize pixel-identical jackets.
   const compat=compare(a,b,(u,v)=>point(p,u,v),(u,v)=>point(q,u,v))
   const error=compare(a,b,(u,v)=>point(p,u,v),(u,v)=>point(p,u,v))
   states.push({name,kind:'front-sleeve',sourcePx:src.width,cssSide:p.side,nativeSide:q.side,centerDelta,layoutNormalizedError:compat,meanRgbError:error})
  }else{
   const translated=marks['streaming-box-row-cover'][0], rows=nodes['.row-cover']
   // On the two narrowest states the first jacket's water is occluded by the live bar.
   // Do not mistake composited player pixels for the image below.
   for(let i=0;i<Math.min(rows.length,3);i++){
    const src=rows[i].rect;if(src[1]+src[3]*.88>638)continue
    const row=marks['stream-row-'+i]?.[0]; assert(row)
    const exp=nodes['.stage-row'][i].rect
    const box=[translated[0],row[1]+(row[3]-translated[3])/2,translated[2],translated[3]]
    const xy=(r,u,v)=>[r[0]+u*r[2],r[1]+v*r[3]]
    // CSS images rasterize at snapped device edges.
    const pa=src.map(Math.round),pb=box.map(Math.round)
    const error=compare(a,b,(u,v)=>xy(pa,u,v),(u,v)=>xy(pb,u,v))
    states.push({name,kind:'row-'+i,cssSide:src[2],rowTopDelta:row[1]-exp[1],meanRgbError:error})
   }
  }
 }
}
const groups=['front-sleeve','row'].map(k=>{const a=states.filter(s=>s.kind.startsWith(k));return {kind:k,count:a.length,range:[Math.min(...a.map(s=>s.meanRgbError)),Math.max(...a.map(s=>s.meanRgbError))],mean:mean(a.map(s=>s.meanRgbError))}})
console.log(JSON.stringify(groups))
const failures=states.filter(s=>s.kind==='front-sleeve'
  ? s.meanRgbError>3.5 || Math.max(...s.centerDelta.map(Math.abs))>1.75 || Math.abs(s.cssSide-s.nativeSide)>1.75
  : s.meanRgbError>1.5 || Math.abs(s.rowTopDelta)>1.75)
const report={states,groups,failures,layoutNormalizationFlags:states.filter(s=>s.layoutNormalizedError>3.5).map(s=>[s.name,s.layoutNormalizedError])}
if(process.argv[4])fs.writeFileSync(process.argv[4],JSON.stringify(report,null,2))

if (failures.length) {console.error(JSON.stringify(failures.map(s=>[s.name,s.kind,s.meanRgbError])));process.exitCode=1}
