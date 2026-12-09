'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict'), { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2).map(p => path.resolve(p))
const read=(dir,key)=>JSON.parse(fs.readFileSync(path.join(dir,key)))
const original=read(source,'mini-art.json'),candidate=read(native,'mini-art.json'),result={}
const pixel=(im,x,y)=>{
  const start=4*(Math.floor((y+0.5)*im.height/184)*im.width+Math.floor((x+0.5)*im.width/440))
  return [...im.data.subarray(start,start+3)]
}
for (const name of ['full','reduced','off','rapid','missing','late','broken','settled']) {
  const src=original[name],host=candidate[name]
  const png=dir=>PNG.sync.read(fs.readFileSync(path.join(dir,name+'.png')))
  const a=png(source),b=png(native)
  const band=(x,y,w,h)=>{let sum=0,n=0,peak=0;for(let yy=y;yy<y+h;yy++)for(let xx=x;xx<x+w;xx++){const x=pixel(a,xx,yy),y=pixel(b,xx,yy);for(let c=0;c<3;c++){const d=Math.abs(x[c]-y[c]);sum+=d;peak=Math.max(peak,d);n++}}return {mean:+(sum/n).toFixed(3),peak}}
  const v=result[name]={art:band(25,29,130,105),flat:band(48,44,34,34),bg:band(350,44,22,14),sample:pixel(b,92,75),reference:pixel(a,92,75),identity:host.art.layers.map(f=>f.id)}
  for(const key of ['art','bg']){
   const frame=host[key].layers.at(-1),ref=src[key].at(-1)
   if(!['rapid','broken'].includes(name)&&(key==='art'||!['missing','late'].includes(name)))assert(Math.abs(frame.alpha-ref.alpha)<=0.006, name+': '+key+' opacity '+frame.alpha+' != '+ref.alpha)
   if(key==='art' && !['rapid','broken'].includes(name))assert(Math.abs(frame.zoom-ref.zoom)<.002,name+' scale')
   if(['full','reduced','late'].includes(name))assert(host[key].layers.length>=2,name+' missing outgoing '+key)
   if(['off','settled','missing'].includes(name))assert.equal(host[key].layers.length,1)
  }
  if(['full','reduced','rapid'].includes(name)){
   const center=pixel(b,113,61),ref=pixel(a,113,61);v.disc={reference:ref,native:center}
   assert(Math.max(...center.map((c,i)=>Math.abs(c-ref[i])))<=4,name+' composited disc differs: '+center+' vs '+ref)
 }
 if(name==='rapid'){assert.deepEqual(v.identity,['A','B','C']);assert.deepEqual(src.art.map(f=>f.cover),v.identity);for(const key of ['art','bg'])for(const [i,f] of host[key].layers.entries()){assert(Math.abs(f.alpha-src[key][i].alpha)<.006,'rapid '+key+' layer '+i+' alpha');assert(Math.abs(f.zoom-src[key][i].zoom)<.002,'rapid '+key+' layer '+i+' zoom')};assert(host.bg.layers.at(-1).id==='C');assert(host.art.layers.at(-1).alpha>0&&host.art.layers.at(-1).alpha<1)}
}
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify(result,null,2))
console.log(JSON.stringify(result));assert.equal(candidate.returnToMain,1)
