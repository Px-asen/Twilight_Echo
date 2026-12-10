'use strict'
// Sample the Chromium reference at the opacity of each actually painted GPUI frame.
// This compares trajectories without mistaking different render cadences for drift.
const fs=require('node:fs'), path=require('node:path'), assert=require('node:assert/strict')
const [source, native, digitSamples]=process.argv.slice(2)
const report=[]
for(const dir of ['next','back']){
  const read=p=>JSON.parse(fs.readFileSync(path.join(p,'wizard-'+dir+'.json'),'utf8'))
  const a=read(source), b=read(native)
  // Keep existing evidence readable: the original body fixture did not yet
  // record the decorative number. New number receipts must have both phases.
  for(const part of (b[0].number ? ['content','number'] : ['content'])) {
  const av=part==='number'?a.map(p=>({...p.number,opacity:p.number.alpha,scale:1})):a
  const live=part==='number'?b.map(p=>p.number):b
  const bv=part==='number' && digitSamples ? JSON.parse(fs.readFileSync(path.join(digitSamples,'digits-'+dir+'.json'),'utf8')):live
  for(const [name,cls] of [['Exit','leave'],['Enter','enter']]){
    const ref=av.filter(p=>p.cls.includes(cls+'-active')).sort((l,r)=>l.opacity-r.opacity)
    const n=bv.filter(p=>p.phase===name && p.alpha>0.05 && p.alpha<0.95)
    const liveMid=live.filter(p=>p.phase===name && p.alpha>0.01 && p.alpha<0.99).length
    assert.ok(liveMid>0,'no actually presented '+part+' '+dir+' '+name)
    const max={y:0,scale:0,blur:0}
    let matched=0
    for(const p of n){
      const i=ref.findIndex(r=>r.opacity>=p.alpha)
      if(i<=0)continue
      const hi=ref[i],lo=ref[i-1],fraction=(p.alpha-lo.opacity)/(hi.opacity-lo.opacity)
      for(const k of Object.keys(max)){
        const v=r=>k==='blur'?(Number.parseFloat(r.filter.replace('blur(',''))||0):r[k]
        const expected=v(lo)+(v(hi)-v(lo))*fraction
        max[k]=Math.max(max[k],Math.abs(p[k]-expected))
      }
      matched++
    }
    assert.ok(matched>=2 && max.y<1 && max.scale<0.002 && max.blur<0.20,dir+' '+name+': '+JSON.stringify({matched,max}))
    assert.ok(fs.statSync(path.join(native,'wizard-'+dir+'-'+cls+'.png')).size>0)
    report.push({part,direction:dir,phase:name,matched,liveMid,sampling:part==='number'&&digitSamples?'fixed clock + live':'live',max})
  }
  const lastExit=bv.findLastIndex(p=>p.phase==='Exit'), firstEnter=bv.findIndex(p=>p.phase==='Enter')
  assert.ok(lastExit>=0 && lastExit<firstEnter && bv.at(-1).phase==='Still', 'overlapping or unfinished scenes')
  }
}
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify(report,null,2))
console.log(JSON.stringify(report,null,2))
