'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')

// Let Chromium draw the production MotionTransition itself. Pausing its WAAPI
// effects at known compositor times avoids counting capturePage latency as motion.
exports.exercise = async ({ win, js, sleep, wait, file }) => {
  win.setContentSize(1040,720)
  await sleep(450)
  const entries = {
    volume: ['.volume-control-button', '.volume-drawer'],
    queue: ['.track-menu-button','.playlist-panel'],
    hifi: ['.hifi-toggle-button','.hifi-overlay']
  }
  const click = async selector => {
    const p = await js('(()=>{const b=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return [Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)]})()')
    for (const type of ['mouseMove','mouseDown','mouseUp']) win.webContents.sendInputEvent({type,x:p[0],y:p[1],...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  const rows = []
  for(const [kind,[trigger,selector]] of Object.entries(entries)){
    await wait('document.querySelector('+JSON.stringify(trigger)+')')
    for(const entering of [true,false]){
      const phase = entering?'enter':'leave'
      await js(`(()=>{const sel=${JSON.stringify(selector)};window.__drawerHandle=null;const on=()=>{const el=document.querySelector(sel);if(!el||el.dataset.motionPhase!==${JSON.stringify(phase)})return;const a=el.getAnimations().find(a=>a.effect.target===el&&a.effect.getKeyframes().some(k=>k.opacity!==undefined));if(a){a.pause();a.currentTime=0;window.__drawerHandle=a;window.__drawerWatch.disconnect()}};window.__drawerWatch=new MutationObserver(on);window.__drawerWatch.observe(document.body,{childList:true,subtree:true,attributes:true,attributeFilter:['data-motion-phase']});return true})()`)
      if (kind === 'hifi' && !entering) {
        for(const type of ['mouseMove','mouseDown','mouseUp']){
          win.webContents.sendInputEvent({type,x:35,y:420,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
        }
      } else await click(trigger)
      await wait('!!window.__drawerHandle')
      const ms=await js('window.__drawerHandle.effect.getComputedTiming().duration')
      assert.equal(ms,entering?280:180)
      for(const p of [0,.12,.35,.72,.98]){
        await js('(()=>{window.__drawerHandle.currentTime='+p*ms+';return true})()')
        await sleep(45)
        const snap=await js(`(()=>{const a=window.__drawerHandle,e=a.effect.target,s=getComputedStyle(e),m=new DOMMatrixReadOnly(s.transform),b=e.getBoundingClientRect();return {x:m.m41,y:m.m42,opacity:+s.opacity,bounds:[b.x,b.y,b.width,b.height],inert:e.inert}})()`)
        const name=kind+'-'+phase+'-'+Math.round(100*p)+'.png'
        fs.writeFileSync(file(name),(await win.webContents.capturePage()).toPNG())
        rows.push({kind,phase,ms,p,file:name,...snap})
      }
      await js('(()=>{window.__drawerHandle.finish();return true})()')
      await sleep(130)
    }
  }
  fs.writeFileSync(file('drawer-reference.json'),JSON.stringify(rows,null,2))
}
