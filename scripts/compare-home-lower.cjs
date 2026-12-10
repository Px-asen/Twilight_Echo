'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{PNG}=require('pngjs')
const [source,native]=process.argv.slice(2,4).map(p=>path.resolve(p)),a=JSON.parse(fs.readFileSync(path.join(source,'receipt.json'))).records,b=JSON.parse(fs.readFileSync(path.join(native,'receipt.json'))).records
const mapping={'.footprint-grid':'home-footprint-grid','.chart-panel':'home-chart-panel','.cal-panel':'home-calendar-panel'}
const records=[],queueChecks=[]
for(const original of a.filter(r=>r.state)){
  const actual=b.find(r=>r.name===original.name);assert(actual,original.name)
  const p=PNG.sync.read(fs.readFileSync(path.join(source,`electron-${original.name}.png`))),q=PNG.sync.read(fs.readFileSync(path.join(native,`gpui-${original.name}.png`)));assert.equal(p.width,q.width);assert.equal(p.height,q.height)
  const pair=new PNG({width:p.width,height:p.height*2+8});pair.data.fill(255);PNG.bitblt(p,pair,0,0,p.width,p.height,0,0);PNG.bitblt(q,pair,0,0,q.width,q.height,0,p.height+8);fs.writeFileSync(path.join(native,`pair-${original.name}.png`),PNG.sync.write(pair))
  const geometry=[]
  function compare(id,s){const n=actual.elements[id]?.[0];assert(n,`${original.name}/${id}`);geometry.push({id,source:s,native:n,delta:n.map((v,i)=>v-s[i])})}
  for(const [selector,id]of Object.entries(mapping))compare(id,original.state.footprint[selector].rect)
  original.state.rows.forEach((row,i)=>compare(`home-rank-${i}`,row.row.rect))
  original.state.albums.forEach((album,i)=>{compare(`home-gallery-${i}`,album.tile.rect);for(const k of['cover','name','artist'])compare(`home-gallery-${i}-${k}`,album[`.gallery-${k}`].rect)})
  original.state.headers.forEach((header,i)=>compare(['home-all-songs-pill','home-footprint-recent','home-gallery-all'][i],header.more.rect))
  records.push({name:original.name,geometry,maxGeometry:Math.max(...geometry.flatMap(g=>g.delta.map(Math.abs)))})
}
for(const name of['rank-playback','album-playback']){const expected=a.find(r=>r.name===name)?.queue;if(!expected)continue;const actual=b.find(r=>r.name===name).queue;assert.deepEqual(actual.ids,expected.ids);assert.equal(actual.index,expected.index);queueChecks.push(name)}
fs.writeFileSync(path.join(native,process.argv[4]||'comparison.json'),JSON.stringify({records,realQueueComparisonsPassed:queueChecks.length===2,queueChecks},null,2));console.log(JSON.stringify(records.map(({name,maxGeometry})=>({name,maxGeometry})),null,2))
if(records.some(r=>r.maxGeometry>2))process.exitCode=1
