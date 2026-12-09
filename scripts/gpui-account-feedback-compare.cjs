'use strict'
// Source Vue and the full DX11 window are sampled at identical CSS elapsed times.
// Compare the live click target separately from the pixels of the growing SVG.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict'), {PNG} = require('pngjs')
const [src, off, host, out] = process.argv.slice(2).map(p=>path.resolve(p))
const read = d => JSON.parse(fs.readFileSync(path.join(d,'account-feedback.json')))
const ref={...read(src).cases,...Object.fromEntries(Object.entries(read(off).cases).filter(([k])=>k==='success-off'))},native=read(host)
assert(native.completed && native.returnedAfterSuccess)
const r=n=>+n.toFixed(3), report={rows:{},success:{},edge:native.edge},problems=[]
for (const k of ['rows-90','rows-600','profile-90','profile-600']) {
  const src=ref[k], v=native.cases[k],delta=src.map((s,i)=>{let y,alpha;if(k.startsWith('rows')){({y,alpha}=v.rows[i]);}else{[y,alpha]=v.profile}return [r((y??0)-s.y),r((alpha??1)-s.alpha)]})
  report.rows[k]=delta;assert(delta.every(([y,a])=>Math.abs(y)<.12&&Math.abs(a)<.015),k+' animation phase drift')
}
function mask(im,d){const scale=im.width/1056;assert.equal(im.height/728,scale);const pixels=new Set(),colors=new Map();for(let y=-35;y<=35;y++)for(let x=-35;x<=35;x++){const i=4*(Math.floor((d[1]+y+.5)*scale)*im.width+Math.floor((d[0]+x+.5)*scale));const [R,G,B]=im.data.subarray(i,i+3);if(G-R>45&&G-B>18){pixels.add((y+35)*71+x+35);const k=[R,G,B].join(',');colors.set(k,(colors.get(k)||0)+1)}}const rgb=[...colors.entries()].sort((a,b)=>b[1]-a[1])[0]?.[0];return {pixels,rgb:rgb?rgb.split(',').map(Number):null}} 
function overlap(a,b){if(!a.size)return b.size?0:1;let yes=0;for(const v of a){if([0,-1,1,-71,71,-72,-70,70,72].some(k=>b.has(v+k)))yes++}return r(yes/a.size)}
for(const k of ['success-0','success-320','success-650','success-1000','success-off']){
 const s=ref[k],target=native.cases[k]?.success;if(!target)throw Error('missing '+k);const q=s[0],c=[q.rect[0]+q.rect[2]/2,q.rect[1]+q.rect[3]/2],reference=k.endsWith('off')?off:src;
 const load=d=>PNG.sync.read(fs.readFileSync(path.join(d,k+'.png')));const a=mask(load(reference),c),b=mask(load(host),target.center);
 const e={centerDelta:target.center.map((v,i)=>r(v-c[i])),strokeDelta:[r(target.circle-s[1].dash),r(target.tick-s[2].dash)],burstDelta:[r(target.scale-q.scale),r(target.alpha-q.alpha)],ink:[a.pixels.size,b.pixels.size],tint:[a.rgb,b.rgb],overlap:[overlap(a.pixels,b.pixels),overlap(b.pixels,a.pixels)]};report.success[k]=e
 assert(e.strokeDelta.every(v=>Math.abs(v)<.08)&&e.burstDelta.every(v=>Math.abs(v)<.015),k+' author CSS phase mismatch');assert(e.overlap.every(v=>v>.95),k+' progressive path pixels differ');if(a.rgb?.some((v,i)=>Math.abs(v-b.rgb[i])>2))problems.push(k+' ink should use the soft success foreground')
}
report.problems=problems;fs.writeFileSync(out,JSON.stringify(report,null,2));console.log(JSON.stringify(report));assert.deepEqual(problems,[])
