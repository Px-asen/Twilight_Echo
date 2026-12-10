'use strict'
// Compare the actual pixels from Electron and GPUI; runtime rectangles only locate the exposed groove/label.
const fs=require('node:fs'),path=require('node:path'),check=require('node:assert/strict'),{PNG}=require('pngjs')
const failures=[];const record=fn=>(...v)=>{try{fn(...v)}catch(e){failures.push(e.message)}};const assert=record(check);assert.equal=record(check.equal);
const [ref,nat]=process.argv.slice(2).map(p=>path.resolve(p))
const read=(d,n)=>JSON.parse(fs.readFileSync(path.join(d,n+'.json'))),img=(d,n)=>PNG.sync.read(fs.readFileSync(path.join(d,n+'.png')))
const names=['01-light-empty','02-dark-empty','03-printed','04-hover','05-playing','06-turn','07-reduced','08-paused','09-previous','10-compact','11-narrow']
const p=(im,x,y)=>[...im.data.slice(4*(Math.floor(y)*im.width+Math.floor(x)),4*(Math.floor(y)*im.width+Math.floor(x))+3)]
const d=(a,b)=>Math.max(...a.map((v,i)=>Math.abs(v-b[i])))
const jacketColors=[[17,51,82],[229,110,75],[239,189,78],[246,230,196],[37,53,87]],forbidden=[[245,22,139],[15,242,56]]
function jacket(im){
 let points=[],bounds=[9999,9999,0,0],counts=Array(5).fill(0),bad=0
 for(let y=190;y<490;y++)for(let x=735;x<1080;x++){
  const c=p(im,x,y),key=jacketColors.findIndex(k=>d(k,c)<=1);if(key<0){if(forbidden.some(k=>d(k,c)<=1))bad++;continue}
  counts[key]++;if(key<3)bounds=[Math.min(bounds[0],x),Math.min(bounds[1],y),Math.max(bounds[2],x),Math.max(bounds[3],y)]
  if(key===1&&d(p(im,x+3,y),jacketColors[2])<3){points.push([x,y])}
 }
 assert(points.length>150,'The gold/orange jacket seam is missing')
 let mx=0,my=0;for(const [x,y] of points){mx+=x;my+=y}mx/=points.length;my/=points.length
 let co=0,v=0;for(const [x,y] of points){co+=(x-mx)*(y-my);v+=(y-my)**2}
 return {angle:-Math.atan(co/v)*180/Math.PI,bounds,counts,cropEdgePixels:bad}
}
function rings(im,b,side){
 const cx=b[0]+b[2]/2,cy=b[1]+b[3]/2,ink=[]
 for(let x=Math.round(cx+.29*side);x<Math.round(cx+.49*side);x++){const col=p(im,x,cy);ink.push((col[0]+col[1]+col[2])/3)}
 let peaks=[];for(let i=1;i<ink.length-1;i++)if(ink[i]>ink[i-1]+1.5&&ink[i]>=ink[i+1])peaks.push(i)
 return peaks.length>1?(peaks.at(-1)-peaks[0])/(peaks.length-1):0
}
const S=Object.fromEntries(names.map(n=>[n,read(ref,n)])),N=Object.fromEntries(names.map(n=>[n,read(nat,n+'-record')]))
const a='03-printed',ra=img(ref,a),na=img(nat,a),source=jacket(ra),native=jacket(na)
for(const v of [source,native]){assert(Math.abs(v.angle+8)<.5,JSON.stringify(v));assert.equal(v.cropEdgePixels,0);assert(Math.min(...v.counts)>1000)}
assert(d(source.bounds,native.bounds)<7,JSON.stringify({source,native}))
const periodSource=S['05-playing'].period
const delta=((N['06-turn'].motion[0][2]-N['05-playing'].motion[0][2])+2*Math.PI)%(2*Math.PI)
const periodNative=2*Math.PI*(N['06-turn'].millis-N['05-playing'].millis)/delta
assert.equal(periodSource,8000);assert(Math.abs(periodNative-8000)<450,periodNative)
for(const n of names){
 const r=S[n],u=N[n];assert.equal(u.index,r.currentIndex,n);assert.equal(u.transport,r.state,n)
 if(n==='11-narrow'){assert.equal(r.art[2],0);assert.equal(u.art,null);continue}
 assert(Math.abs(r.side-u.motion[0][0])<2.5,n);assert.equal(u.motion[0][3],r.live&&!r.reduced?1:0,n)
 const refOffset=parseFloat(r.translate)||0;assert(Math.abs(u.motion[0][1]-refOffset)<1.4,n)
}
assert.equal(N['03-printed'].cover,'cover://record-test.png');assert.equal(N['02-dark-empty'].cover,null)
assert.equal(N['10-compact'].motion[0][0],136)
const reduced=read(nat,'07-reduced-still-record')
assert.equal(reduced.transport,'playing');assert.equal(reduced.motion[0][2],N['07-reduced'].motion[0][2])
function labelDifference(one,two,b){
 const cx=Math.round(b[0]+b[2]/2),cy=Math.round(b[1]+b[3]/2),rows=[];for(let y=-21;y<=21;y++)for(let x=16;x<=29;x++)if(x*x+y*y<31*31)rows.push(d(p(one,cx+x,cy+y),p(two,cx+x,cy+y)))
 return rows.filter(i=>i>9).length/rows.length
}
let turnPixels=labelDifference(img(nat,'05-playing'),img(nat,'06-turn'),N['05-playing'].art[0]),reducedPixels=labelDifference(img(nat,'07-reduced'),img(nat,'07-reduced-still'),N['07-reduced'].art[0])
assert(turnPixels>.07,turnPixels);assert(reducedPixels<.015,reducedPixels)
const spacing=[rings(ra,S[a].disc,S[a].side),rings(na,N[a].art[0],N[a].motion[0][0])];assert(spacing.every(v=>Math.abs(v-4)<.3),JSON.stringify(spacing))
const wash=[[1150,280],[1150,420],[1020,201],[715,270]].map(([x,y])=>({x,y,source:p(ra,x,y),native:p(na,x,y)}))
assert(wash.every(v=>d(v.source,v.native)<32),JSON.stringify(wash))
// Align within each observed sleeve rather than comparing different native window chrome.
const fallback={}
for(const name of ['01-light-empty','02-dark-empty']){
 const si=img(ref,name),ni=img(nat,name),sr=S[name].frame,nr=N[name].art[1]
 const center=r=>[r[0]+r[2]/2,r[1]+r[3]/2], [a,b]=[center(sr),center(nr)]
 const sn=Math.sin(-8*Math.PI/180),cs=Math.cos(-8*Math.PI/180)
 const at=(im,c,side,u,v)=>p(im,c[0]+(cs*u-sn*v)*side,c[1]+(sn*u+cs*v)*side)
 let sum=0,count=0,lo=255,hi=0
 for(let y=-8;y<=8;y++)for(let x=-8;x<=8;x++){
   const l=at(si,a,S[name].side,x/20,y/20),r=at(ni,b,N[name].motion[0][0],x/20,y/20)
   sum+=d(l,r);count++;lo=Math.min(lo,...r);hi=Math.max(hi,...r)
 }
 const mean=sum/count;fallback[name]={meanChannelError:mean,observedChannelRange:hi-lo}
 assert(mean<7 && hi-lo>42,JSON.stringify(fallback[name]))
}
const result={source,native,fallback,periodMs:[periodSource,periodNative],grooveSpacingPx:spacing,turnPixels,reducedPixels,wash,queue:'a1 → a2 → a1',bridge:'bridge-pcm'}
if(failures.length)throw new Error(failures.join('\n'));
fs.writeFileSync(path.join(nat,'record-review.json'),JSON.stringify(result,null,2))
const pref=path.relative(nat,ref).split(path.sep).join('/')
const titles=['浅色缺图','深色缺图','实体封套，居中裁剪','悬停推片','点播当前录音','转动中的双色标签','播放但减弱动效','暂停','换回首曲','136px 封套','窄窗隐藏唱片']
fs.writeFileSync(path.join(nat,'index.html'),`<meta charset=utf-8><title>首页唱片：Windows 实窗</title><style>body{font:16px/1.55 system-ui;max-width:1600px;margin:3vw auto;color:#172235;background:#f8f8f6}section>div{display:grid;grid-template-columns:1fr 1fr;gap:8px}img{width:100%}section{margin:2em 0}</style><h1>默认本地首页：封套与转动的唱片</h1><p>左：原版 Electron。右：GPUI。<a href="record-review.json">几何、纹距、材质与播放状态读回</a></p>${names.map((n,i)=>`<section><h2>${titles[i]}</h2><div><a href="${pref}/${n}.png"><img loading=lazy src="${pref}/${n}.png"></a><a href="${n}.png"><img loading=lazy src="${n}.png"></a></div></section>`).join('')}`)
console.log(JSON.stringify(result,null,2))
