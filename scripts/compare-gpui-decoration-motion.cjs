'use strict'
// Compare compositor poses first, then inspect actual pixels at corresponding locations.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { PNG } = require('pngjs')
const [suite, reference, candidate] = process.argv.slice(2)
assert.ok(['onboarding', 'account'].includes(suite) && reference && candidate, 'expected onboarding|account ELECTRON GPUI')
const read = (dir, file) => JSON.parse(fs.readFileSync(path.join(dir, file), 'utf8'))
const img = (dir, key) => PNG.sync.read(fs.readFileSync(path.join(dir, key + '.png')))
const name = suite + '-motion.json', ref = read(reference, name), native = read(candidate, name)
const points = [[46,92],[174,210],[240,146],[41,407],[132,607],[874,165],[930,563],[667,620]]
const patch = (im, x, y, scale, radius = 6) => {
  const avg = [0,0,0]; let n = 0
  for (let j = -radius; j <= radius; j++) for (let i = -radius; i <= radius; i++) {
    const ix = Math.floor((x+i+0.5)*scale), iy = Math.floor((y+j+0.5)*scale)
    assert.ok(ix >= 0 && ix < im.width && iy >= 0 && iy < im.height, 'patch outside viewport')
    for (let c = 0; c < 3; c++) avg[c] += im.data[(iy*im.width+ix)*4+c]
    n++
  }
  return avg.map(v => +(v/n).toFixed(2))
}
const matrix = p => {
  const [x,y,s,t,d] = p ?? [0,0,1,1,0], rad = d*Math.PI/180
  return [s*Math.cos(rad),s*Math.sin(rad),-t*Math.sin(rad),t*Math.cos(rad),x,y]
}
const all = [], problems = []
for (const [key, src] of Object.entries(ref)) {
  const n = native[key]
  assert.ok(n, 'missing frame '+key)
  const a=img(reference,key), b=img(candidate,key)
  const viewport=suite==='onboarding'?n.viewport:read(reference,'account-viewport.json')
  const [vw,vh]=viewport, sf=b.width/vw
  assert.ok(Math.abs(b.height-vh*sf)<=1 && a.width===vw && a.height===vh, 'viewport: '+key)
  const leaves=suite==='onboarding'?['.onb-blob-a','.onb-blob-b','.onb-blob-c','.onb-halo','.onb-ring']:['.sky-blob-a','.sky-blob-b','.qr-scanline','.qr-dot']
  const poses=suite==='onboarding'?[...n.poses]:[...n.sky,n.scan,n.dot]
  // Under reduced motion the ring retains its non-animated layout transform.
  if(suite==='onboarding' && n.tier!==280)poses[4]=[-Math.min(.72*vh,.6*vw)/2,-Math.min(.72*vh,.6*vw)/2,1,1,0]
  const diffs=leaves.filter(id=>src[id]).map(id=>{
    const i=leaves.indexOf(id),v=matrix(poses[i]),r=src[id].matrix
    const alpha=suite==='onboarding'?(i===4?n.ringAlpha:src[id].alpha):(i===2?n.scanAlpha:i===3?n.dotAlpha:1)
    const dx=Math.max(...v.slice(4).map((e,j)=>Math.abs(e-r[4+j]))),coeff=Math.max(...v.slice(0,4).map((e,j)=>Math.abs(e-r[j])))
    if(dx>.08||coeff>.001||Math.abs((alpha??1)-src[id].alpha)>.001)problems.push({key,id,actual:v,expected:r,alpha,expectedAlpha:src[id].alpha})
    return {id,px:+dx.toFixed(4),coefficient:+coeff.toFixed(5)}
  })
  const samples=points.map(([x,y])=>({x,y,ref:patch(a,x,y,1),native:patch(b,x,y,sf)}))
  const mean=samples.reduce((total,p)=>total+p.ref.reduce((sum,v,c)=>sum+Math.abs(v-p.native[c]),0),0)/(samples.length*3)
  if(suite==='onboarding' && mean>2)problems.push({key,skyPatchMean:mean})
  all.push({key,diffs,samples,patchMean:+mean.toFixed(3)})
}
// A stuck sky can still emit plausible model values. Swapping its 8 s and 18 s
// images must make the measured RGB match worse in both directions.
if(suite==='onboarding') {
  const a=all.find(p=>p.key==='onboarding-full-8000'), b=all.find(p=>p.key==='onboarding-full-18000')
  for(const [x,y] of [[a,b],[b,a]]) {
    const wrong=x.samples.reduce((sum,p,i)=>sum+p.ref.reduce((r,v,c)=>r+Math.abs(v-y.samples[i].native[c]),0),0)/(x.samples.length*3)
    if(wrong<=x.patchMean+1)problems.push({key:x.key,noVisibleMotion:true})
  }
}
if(suite==='account') {
  const sourceLine=ref['ready-600']['.qr-scanline'].rect
  const box=native['ready-600'].qr[0]
  const pairs=[[reference,sourceLine[0],sourceLine[1]],[candidate,box[0]+14,box[1]+84]]
  for(const [dir,x,y] of pairs){
    const before=img(dir,'ready-0'),during=img(dir,'ready-600'),scale=before.width/read(reference,'account-viewport.json')[0]
    const i=patch(before,x+6,y+43,scale,0), j=patch(during,x+6,y+43,scale,0)
    if(i[0]-j[0]<60 || j[2]-j[0]<65)problems.push({key:'ready-600',missingScanInk:true,i,j})
  }
}
const out={problems,frames:all}
fs.writeFileSync(path.join(candidate,suite+'-comparison.json'),JSON.stringify(out,null,2))
console.log(JSON.stringify({frames:all.length,problems},null,2))
if(problems.length)process.exitCode=1
