'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{PNG}=require('pngjs')
const [src,host,sparse,out,controlsDir] = process.argv.slice(2).map(p=>path.resolve(p)),read=(d,f)=>JSON.parse(fs.readFileSync(path.join(d,f+'.json'))),ref=read(src,'receipt').states,thin=read(sparse,'receipt')
const round=n=>+n.toFixed(3),states=['rise-0','rise-40','rise-120','rise-320','rise-700','reduced','off'];assert(thin.completed&&thin.sparse)
const snap=Object.fromEntries(states.map(k=>[k,read(host,k)]));const native=fs.existsSync(path.join(host,'receipt.json'))?read(host,'receipt'):{cases:snap, returnAlpha:fs.readdirSync(host).filter(v=>/^return-\d+\.json$/.test(v)).sort().map(f=>JSON.parse(fs.readFileSync(path.join(host,f))).sections?.hero?.alpha).filter(v=>v!=null)}
assert(native.returnAlpha[0]<.15&&native.returnAlpha.at(-1)>.999);const b=snap['rise-40'].targets['disc-hero-open'],st=snap['rise-40'].targets['legacy-stage-open'],idle=snap['rise-700'].targets['legacy-stage-open'];native.edge??=[b[0]+b[2]/2,b[1]+b[3]-1];native.missedScaledEdge??=[idle[0]+idle[2]-1,st[1]+st[3]/2];
function compare(v,s,k){assert.deepEqual(Object.keys(v.sections).sort(),Object.keys(s.sections).sort(),k);let maxY=0,maxScale=0,maxAlpha=0;for(const [name,a] of Object.entries(s.sections)){const n=v.sections[name];assert.equal(n.index,a.index);assert.equal(n.count,a.count);if(k!=='off'&&k!=='reduced')assert.equal(n.delay,a.delay);maxY=Math.max(maxY,Math.abs(n.y-a.y));maxScale=Math.max(maxScale,Math.abs(n.scale-a.scale));maxAlpha=Math.max(maxAlpha,Math.abs(n.alpha-a.alpha))}assert(maxY<.015&&maxScale<.0001&&maxAlpha<.0001,k+' CSS sampler differs');return [round(maxY),round(maxAlpha),+maxScale.toFixed(6)]}
const report={cases:Object.fromEntries(states.map(k=>[k,compare(native.cases[k],ref[k],k)])),sparse:compare(thin.cases['rise-120'],ref['sparse-120'],'sparse'),returnAlpha:native.returnAlpha,hit:native.edge,miss:native.missedScaledEdge}
const logical=(im,b,u,v)=>{const z=im.width/1180;const x=Math.floor((b[0]+b[2]*u)*z),y=Math.floor((b[1]+b[3]*v)*z);return [...im.data.subarray((im.width*y+x)*4,(im.width*y+x)*4+3)].reduce((a,b)=>a+b)/3}
function buttonInk(dir,k,b){const im=PNG.sync.read(fs.readFileSync(path.join(dir,k+'.png')));return round(logical(im,b,.115,-.12)-logical(im,b,.115,.5))}
report.paint={};report.targetFit={};const base=native.cases.off;for(const k of ['rise-40','rise-120','rise-320','off']){
 const n=native.cases[k],s=ref[k],t=n.sections.hero;const delta=[];for(const id of ['disc-hero-play','disc-hero-open','legacy-stage-open']){
  const [x,y,w,h]=base.targets[id],b=base.sections.hero.base;const cx=b[0]+b[2]/2,cy=b[1]+b[3]/2;const expected=[cx+(x-cx)*t.scale,cy+(y-cy)*t.scale+t.y,w*t.scale,h*t.scale];delta.push(Math.max(...expected.map((v,i)=>Math.abs(v-n.targets[id][i]))));
 }report.targetFit[k]=round(Math.max(...delta));assert(report.targetFit[k]<1.45,k+' hitbox and visual projection diverge');
 const contrast=[buttonInk(src,k,s.targets['disc-hero-play']),buttonInk(host,k,n.targets['disc-hero-play'])];report.paint[k]=contrast;assert(contrast.every(c=>c>10),k+' missing actual pill ink')
}
if(controlsDir){const c=read(controlsDir,'controls');assert(c.completed&&c.queue.total===225&&c.queue.index===1&&c.queue.ids.length===225);report.controls={keyboard:c.keyboard,queue:[c.queue.total,c.queue.index]}}
fs.writeFileSync(out,JSON.stringify(report,null,2));console.log(JSON.stringify(report))
