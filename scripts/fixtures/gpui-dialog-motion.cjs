'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
exports.exercise = async ({ win, js, wait, sleep, file }) => {
  win.webContents.setFrameRate(60)
  const click = async s => {
    const [x,y] = await js('(()=>{const b=document.querySelector('+JSON.stringify(s)+').getBoundingClientRect();return [Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)]})()')
    for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  const arm = async (dlg,phase) => js(`(()=>{const stop=performance.now()+1800;window.__dialogAnimations=[];function tick(){const d=document.querySelector(${JSON.stringify(dlg)});if(d?.dataset.motionPhase===${JSON.stringify(phase)}){const a=d.getAnimations({subtree:true}).filter(a=>a.effect.target===d);if(a.length){for(const fx of a)fx.pause();window.__dialogAnimations=a;return}}if(performance.now()<stop)requestAnimationFrame(tick)}requestAnimationFrame(tick);return true})()`)
  for(const [name,opener,dlg,closer] of [
    ['dialog','[aria-label="重命名歌单"]','.playlist-action-dialog','button[type=button]'],
    ['info','.track-row .track-title','.track-info-dialog','[aria-label="关闭歌曲信息"]']
  ]){
  const frames=[]
  await wait('document.querySelector('+JSON.stringify(opener)+')')
  for(const phase of ['enter','leave']){
    await arm(dlg,phase)
    await click(phase==='enter'?opener:dlg+' '+closer)
    await wait('window.__dialogAnimations.length>0')
    const duration=await js('window.__dialogAnimations[0].effect.getTiming().duration')
    assert.equal(duration,phase==='enter'?200:140)
    for(const elapsed of [0,.07,.12,.20,.28,.37,.46,.56,.65,.8].map(t=>Math.round(t*duration)).concat(duration-1)){
      await js('(()=>{for(const a of window.__dialogAnimations)a.currentTime='+elapsed+';return true})()')
      await sleep(45)
      const state=await js(`(()=>{const d=document.querySelector(${JSON.stringify(dlg)}),s=getComputedStyle(d),b=d.getBoundingClientRect();return {opacity:Number(s.opacity),scale:new DOMMatrix(s.transform).a,backdropOpacity:Number(getComputedStyle(d,'::backdrop').opacity),inert:d.inert,modal:d.matches(':modal'),bounds:[b.x,b.y,b.width,b.height],focus:document.activeElement?.tagName,viewport:[innerWidth,innerHeight]}})()`)
      const filename=`${name}-${phase}-${elapsed}.png`
      fs.writeFileSync(file(filename),(await win.webContents.capturePage()).toPNG())
      frames.push({...state,phase,elapsed,duration,file:filename})
      assert.equal(state.inert,phase==='leave')
      assert.equal(state.modal,true)
    }
    await js('(()=>{for(const a of window.__dialogAnimations)a.play();return true})()')
    await sleep(240)
  }
  if(name==='dialog')assert.equal(await js("document.activeElement?.getAttribute('aria-label')"),'重命名歌单')
  fs.writeFileSync(file(name+'-motion.json'),JSON.stringify(frames,null,2))
  }
}
