'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const [source,native]=process.argv.slice(2)
const load=d=>JSON.parse(fs.readFileSync(path.join(d,'meta.json')))
const a=load(source),b=load(native),pairs=[]
assert.equal(a.next,1);assert.equal(b.next,1)
for(const mode of ['full','reduced','off'])for(const [i,phase] of ['leave','enter','settled'].entries()){
  const original=a[mode][i],current=b.poses[mode][i]
  assert.equal(current.text,original.text)
  const dy=Math.abs(current.dy-original.dy),alpha=Math.abs(current.alpha-original.alpha)
  assert.ok(dy<0.055&&alpha<0.002,`${mode}:${phase} position ${dy} opacity ${alpha}`)
  pairs.push({mode,phase,text:current.text,dy,alpha})
}
fs.writeFileSync(path.join(native,'meta-comparison.json'),JSON.stringify(pairs,null,2))
console.log('Stable frame, inward/outward phase and active title agree for all '+pairs.length+' pairs.')
