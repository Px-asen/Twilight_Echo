'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{PNG}=require('pngjs')
const [source,native]=process.argv.slice(2,4).map(p=>path.resolve(p))
const originals=JSON.parse(fs.readFileSync(path.join(source,'receipt.json'))).records
const actuals=JSON.parse(fs.readFileSync(path.join(native,'receipt.json'))).records
const pixel=(p,x,y)=>[...p.data.subarray((Math.round(y)*p.width+Math.round(x))*4,(Math.round(y)*p.width+Math.round(x))*4+3)]
const points=[[.25,.25],[.5,.5],[.75,.75],[.5,.8]]
const records=[]
for(const {name,state} of originals.filter(r=>r.state)){
  const actual=actuals.find(r=>r.name===name);assert(actual,name)
  const a=PNG.sync.read(fs.readFileSync(path.join(source,`electron-${name}.png`))),b=PNG.sync.read(fs.readFileSync(path.join(native,`gpui-${name}.png`)))
  assert.equal(a.width,b.width);assert.equal(a.height,b.height)
  const pair=new PNG({width:a.width,height:a.height*2+8});pair.data.fill(255)
  PNG.bitblt(a,pair,0,0,a.width,a.height,0,0);PNG.bitblt(b,pair,0,0,b.width,b.height,0,a.height+8)
  fs.writeFileSync(path.join(native,`pair-${name}.png`),PNG.sync.write(pair))
  const cards=state.cards.map((c,i)=>{
    const n=actual.cards[i];assert.equal(n.state.track,c.id)
    const geometry=Object.fromEntries(['card','cover','name','artist'].map(k=>[k,{source:c[k].rect,native:n[k][0],delta:n[k][0].map((v,j)=>v-c[k].rect[j])}]))
    const samples=points.filter(([_x,y])=>c.cover.rect[1]+y*c.cover.rect[3]<a.height-100).map(([x,y])=>{
      const s=c.cover.rect,t=n.cover[0],original=pixel(a,s[0]+s[2]*x,s[1]+s[3]*y),target=pixel(b,t[0]+t[2]*x,t[1]+t[3]*y)
      return {at:[x,y],source:original,native:target,maxDelta:Math.max(...original.map((v,j)=>Math.abs(v-target[j])))}
    })
    return {id:c.id,geometry,samples}
  })
  records.push({name,cards})
}
const playback=actuals.find(r=>r.name==='click-playback').queue
assert.deepEqual(playback.ids,originals.find(r=>r.name==='click-playback').queue.ids);assert.equal(playback.index,10)
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify({points,records,playback},null,2))
const summary=records.map(r=>({name:r.name,maxGeometry:Math.max(...r.cards.flatMap(c=>Object.values(c.geometry).flatMap(g=>g.delta.map(Math.abs)))),maxPixel:Math.max(...r.cards.flatMap(c=>c.samples.map(s=>s.maxDelta)))}))
console.log(JSON.stringify(summary,null,2))
if(summary.some(r=>r.maxGeometry>1.5||r.maxPixel>3))process.exitCode=1
