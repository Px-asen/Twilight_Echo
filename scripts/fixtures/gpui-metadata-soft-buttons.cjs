'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.exercise=async({win,js,sleep,wait,file,history})=>{
  const box=async(sel)=>js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});const b=e.getBoundingClientRect();return {x:Math.round(b.x+b.width/2),y:Math.round(b.y+b.height/2)}})()`)
  const input=(type,p)=>win.webContents.sendInputEvent({type,...p,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  const click=async sel=>{const p=await box(sel);for(const t of ['mouseMove','mouseDown','mouseUp'])input(t,p)}
  const state=async(sel)=>js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)}),s=getComputedStyle(e),r=e.getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,hover:e.matches(':hover'),active:e.matches(':active'),focus:e.matches(':focus-visible'),disabled:e.disabled,bg:s.backgroundColor,fg:s.color,border:s.border,opacity:s.opacity,radius:s.borderRadius,pad:s.padding,font:s.font,fontSize:s.fontSize,weight:s.fontWeight,lineHeight:s.lineHeight,scale:s.scale,transform:s.transform,transition:s.transition,cursor:s.cursor,outline:s.outline,offset:s.outlineOffset}})()`)
  const enter=async sel=>{await js(`document.querySelector(${JSON.stringify(sel)}).scrollIntoView({block:'center',behavior:'instant'})`);await sleep(150)}
  const coords= {x:12,y:130},values={}
  const snap=async(name,sel)=>{values[name]=await state(sel);fs.writeFileSync(file('soft-'+name+'.png'),(await win.webContents.capturePage()).toPNG())}
  await click('.title-bar-tools button.settings-btn:not(.plugin-titlebar-btn):not(.zones-btn):not(.appearance-btn):not(.dsp-btn)')
  await wait('document.querySelector("[data-settings-category=library]")');await click('[data-settings-category=library]')
  const toggle='#music-metadata button[aria-controls]',availability='#setting-metadata-sources .soft-button'
  await wait('document.querySelector("#music-metadata button[aria-controls]")');await enter(toggle);await click(toggle);await wait('!!document.querySelector("#music-metadata-content .soft-button") && !document.querySelector("#music-metadata-content .soft-button").disabled')
  const first='#music-metadata-content > .metadata-sources-heading .soft-button'
  await enter(first);input('mouseMove',coords);await sleep(250);await snap('normal',first)
  const p=await box(first);input('mouseMove',p);await sleep(30);await snap('hover-mid',first);await sleep(260);await snap('hover',first)
  input('mouseDown',p);await sleep(210);await snap('pressed',first);input('mouseMove',coords);input('mouseUp',coords);await sleep(180)
  await enter(availability);history.holdPolicy();try{
    await click(availability);await wait(`document.querySelector(${JSON.stringify(availability)}).disabled`);await sleep(180);await snap('disabled-hover',availability)
    input('mouseMove',coords);await sleep(180);await snap('disabled',availability);assert.equal((await state(first)).disabled,true)
  }finally{history.releasePolicy()}
  await wait(`!document.querySelector(${JSON.stringify(availability)}).disabled`);await snap('available',availability)
  await enter(first);await js(`document.querySelector(${JSON.stringify(toggle)}).focus({preventScroll:true})`);input('mouseMove',coords);
  win.webContents.sendInputEvent({type:'keyDown',keyCode:'Tab'});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Tab'});
  await wait(`document.activeElement===document.querySelector(${JSON.stringify(first)})`);await snap('keyboard',first);
  await click(first);await wait('document.querySelector("#setting-metadata-new-imports [role=switch]").getAttribute("aria-checked")==="true"')
  fs.writeFileSync(file('soft-result.json'),JSON.stringify(values,null,2))
}
