'use strict'
// Compare compositor positions separately from font metrics: a different text
// advance must not disguise a wrong clock, wrap mode, or clipping threshold.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2)
const read = p => JSON.parse(fs.readFileSync(path.join(p, 'marquee.json')))
const a=read(source), b=read(native), report=[]
for (const name of Object.keys(a)) {
  for (const field of ['title','artist']) {
    const e=a[name][field], g=b[name][field]
    assert.equal(!g,!e,name+' '+field+' single-line vs headline')
    if(!e)continue
    assert.equal(g.overflow,e.overflow,name+' '+field+' overflow')
    const advance=e.width+48, travel=e.x/advance, error=Math.abs(g.x-travel*(g.width+48))
    assert.ok(error<0.025,name+' '+field+' scroll phase '+error)
    assert.ok(Math.abs(e.left-g.left)<0.05,name+' '+field+' leading mask')
    if(e.overflow&&name!=='off')assert.ok(Math.abs(e.duration-g.duration)<=0.3,name+' '+field+' duration '+g.duration+' vs '+e.duration)
    report.push({name,field,widthDelta:g.width-e.width,rectDelta:g.rect.map((v,i)=>v-e.rect[i]),nativeSeconds:g.duration,referenceSeconds:e.duration,phaseErrorPx:error})
  }
}
function inkChange(dir,labels,scale,rect){
  const [a,b]=labels.map(n=>PNG.sync.read(fs.readFileSync(path.join(dir,n+'.png'))))
  let changed=0
  for(let y=Math.ceil(rect[1]*scale);y<Math.floor((rect[1]+rect[3])*scale);y++)
    for(let x=Math.ceil(rect[0]*scale);x<Math.floor((rect[0]+rect[2])*scale);x++){
      const i=(y*a.width+x)*4
      if(Math.abs(a.data[i]-b.data[i])>48)changed++
    }
  return changed
}
const ink={}
for(const [dir,r,tag,scale] of [[source,a,'reference',1],[native,b,'native',b.reading.scale]]){
  ink[tag]=inkChange(dir,['loop','travelling'],scale,r.loop.title.rect)
  assert.ok(ink[tag]>120,tag+' title ink did not move')
}
assert.ok(b.live?.length===3 && b.live[2]<b.live[1] && b.live[0]===0,'native paused window did not wake')
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify({report,ink,live:b.live},null,2))
console.log(JSON.stringify({cases:report.length,ink,live:b.live,maxAdvanceDiff:Math.max(...report.map(r=>Math.abs(r.widthDelta))),maxPhaseError:Math.max(...report.map(r=>r.phaseErrorPx))}))
