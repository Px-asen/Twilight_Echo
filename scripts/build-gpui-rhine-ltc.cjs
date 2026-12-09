'use strict'
// Extract the unchanged Three.js LTC lookup tables shipped by pinned Rhine 0.2.9.
// Numeric data is parsed as JSON; the plugin bundle is never evaluated here.
const fs=require('node:fs'), path=require('node:path'), assert=require('node:assert/strict')
const root=path.resolve(process.argv[2]||'.cache/official-plugins-20261125/installed/com.twilightecho.experience.rhine-lab/0.2.9')
const out=path.resolve(process.argv[3]||'crates/twilight-gpu-fx/shaders/rhine_environment')
const manifest=JSON.parse(fs.readFileSync(path.join(root,'plugin.json'),'utf8'))
assert.equal(manifest.id,'com.twilightecho.experience.rhine-lab');assert.equal(manifest.version,'0.2.9')
const source=fs.readFileSync(path.join(root,'dist/assets/music-app-BVvtovYj.js'),'utf8')
const start=source.indexOf('class Dr{static init(){const e=[')
assert(start>=0)
const first=source.indexOf('[',start), middle=source.indexOf('],t=[',first), end=source.indexOf('],i=new Float32Array(e)',middle)
assert(middle>first&&end>middle)
const numeric=raw=>JSON.parse(raw.replace(/(^|[[,])(-?)\./g,'$1$20.'))
const arrays=[numeric(source.slice(first,middle+1)),numeric(source.slice(middle+4,end+1))]
fs.mkdirSync(out,{recursive:true})
for(let n=0;n<arrays.length;n++){
  assert.equal(arrays[n].length,64*64*4)
  assert(arrays[n].every(Number.isFinite))
  const data=Buffer.alloc(arrays[n].length*4)
  arrays[n].forEach((v,i)=>data.writeFloatLE(v,i*4))
  fs.writeFileSync(path.join(out,`ltc-${n+1}.rgba32f`),data)
}
fs.writeFileSync(path.join(out,'ltc-source.json'),JSON.stringify({package:manifest.id,version:manifest.version,source:'dist/assets/music-app-BVvtovYj.js, class Dr (Three.js RectAreaLightTexturesLib)',format:'64x64 RGBA float32 little endian, original row order',license:'MIT, three.js authors; see LICENSE.txt',files:['ltc-1.rgba32f','ltc-2.rgba32f']},null,2))
console.log(JSON.stringify({out,entries:arrays.map(a=>a.length)}))
