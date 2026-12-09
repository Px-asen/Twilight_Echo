'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.exercise=async({win,js,wait,sleep,file})=>{
 win.setContentSize(1040,720)
 const mouse=(x,y)=>{for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})}
 const click=async(sel)=>{const [x,y]=await js(`(()=>{const a=document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect();return [Math.round(a.x+a.width/2),Math.round(a.y+a.height/2)]})()`);mouse(x,y)}
 const records=[]
 const trace=async(name,selectors,trigger)=>{
  const spec=JSON.stringify(selectors)
  await js(`(()=>{const sels=${spec};window.__hostEffects=[];let paused=[];const find=()=>{const els=sels.map(s=>document.querySelector(s));if(els.some(e=>!e))return;let jobs=els.map(e=>e.getAnimations().find(a=>a.effect.target===e&&a.effect.getKeyframes().some(k=>k.opacity!==undefined)));if(jobs.some(a=>!a))return;for(let i=0;i<els.length;i++){for(const e of [els[i],...els[i].querySelectorAll('.experience-flyout-panel')])for(const a of e.getAnimations()){if(a.effect.target===e&&!paused.includes(a)&&(a.effect.getKeyframes().some(k=>k.opacity!==undefined||k.transform!==undefined))){a.pause();a.currentTime=0;paused.push(a)}}}window.__hostEffects=paused;window.__hostWatch.disconnect()};window.__hostWatch=new MutationObserver(find);window.__hostWatch.observe(document.body,{subtree:true,attributes:true,childList:true});return true})()`)
  await trigger();await wait('window.__hostEffects.length>0')
  for(const t of [0,34,74,116,138]){
   await js(`(()=>{for(const a of window.__hostEffects)a.currentTime=Math.min(a.effect.getComputedTiming().duration-1,${t});return true})()`);await sleep(48)
   const states=await js(`(()=>${spec}.map(s=>{const e=document.querySelector(s),moving=e.querySelector('.experience-flyout-panel')||e,m=new DOMMatrixReadOnly(getComputedStyle(moving).transform),b=moving.getBoundingClientRect(),shade=e.querySelector('.experience-flyout-backdrop')?.getBoundingClientRect();return {opacity:+getComputedStyle(e).opacity,x:m.m41,y:m.m42,inert:e.inert,bounds:[b.x,b.y,b.width,b.height],shade:shade?[shade.x,shade.y,shade.width,shade.height]:null}}))()`)
   const path=name+'-'+t+'.png';fs.writeFileSync(file(path),(await win.webContents.capturePage()).toPNG());records.push({file:path,name,t,states})
  }
  await js('(()=>{for(const a of window.__hostEffects)a.finish();return true})()');await sleep(100)
 }
 await click('.hifi-toggle-button');await wait('document.querySelector(".deck-stack")');await sleep(350)
 const buttons=['链路','输出','DSP','工具','歌词']
 for(const j of [1,2,3,4,0]){
  const sel=await js(`(()=>{const e=[...document.querySelectorAll('.deck-rail-btn')].find(b=>b.innerText.trim()===${JSON.stringify(buttons[j])});if(!e)throw Error('no tab: '+${JSON.stringify(buttons[j])});e.dataset.sectionTest=String(${j});return '.deck-rail-btn[data-section-test="'+${j}+'"]'})()`)
  await trace('section-'+j,['.deck-stack[data-motion-phase="enter"]','.deck-stack[data-motion-snapshot="true"]'],()=>click(sel))
 }
 mouse(30,420);await sleep(300)
 await trace('experience-enter',['.experience-flyout[data-motion-phase="enter"]'],()=>click('.plugin-titlebar-btn'))
 await trace('experience-leave',['.experience-flyout[data-motion-phase="leave"]'],()=>click('.experience-flyout-close'))
 assert(records.some(r=>r.name==='section-0'&&r.t===0&&r.states[0].y<0))
 fs.writeFileSync(file('host-panels.json'),JSON.stringify(records,null,2))
}
