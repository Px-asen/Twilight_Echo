'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async({win,js,wait,sleep,file,settings})=>{
  win.webContents.debugger.attach('1.3')
  const click=async(selector)=>{
    const point=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2}})()`)
    for(const type of ['mouseMoved','mousePressed','mouseReleased'])await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent',{type,...point,button:type==='mouseMoved'?'none':'left',clickCount:type==='mouseMoved'?0:1})
    await sleep(500)
  }
  const shot=async(name)=>{
    await sleep(350);assert(!win.isVisible()&&!win.isFocused())
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    const state=await js(`(()=>{const p=document.querySelector('.appearance-page');const rect=e=>{const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]};return{text:p.innerText,parts:[...p.querySelectorAll('[data-creator-part]')].map(e=>({id:e.dataset.creatorPart,selected:e.getAttribute('aria-pressed'),rect:rect(e)})),preview:[...p.querySelectorAll('.appearance-preview-scene')].map(rect),theme:document.documentElement.dataset,diagnostics:window.shellDiagnostics()}})()`)
    fs.writeFileSync(file(name+'.json'),JSON.stringify({hidden:true,...state},null,2))
  }
  const open=async()=>{await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');await click('[aria-label="主题选项"]');await js(`(()=>{const e=[...document.querySelectorAll('.appearance-theme-options button')].find(e=>e.textContent.trim()==='主题属性与历史');if(!e)throw Error('history');e.click()})()`);await sleep(600);await click('[data-creator-part="overview"]')}
  await js('window.previewBoundary=true')
  await open();await shot('00-default-overview')
  const before=await js('window.shellDiagnostics().calls["settings.update"]||0')
  const toneButton=await js(`(()=>{const e=[...document.querySelectorAll('.title-bar button')].find(e=>/浅色预览|深色预览/.test(e.textContent+' '+e.getAttribute('title')));if(!e)throw Error('tone');e.dataset.appearanceTone='yes';return e.textContent})()`)
  await click('[data-appearance-tone="yes"]');await shot('01-dark-preview')
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before,'preview tone wrote settings')
  await click('[data-appearance-tone="yes"]')
  for(const part of ['inner-panel','navigation','player-bar','card','global-font','appearance-theme','player-page']){
    await click('[data-creator-part="'+part+'"]');await shot('02-part-'+part)
  }
  await click('[data-creator-part="overview"]')
  for(const id of ['twilight-echo-default','aurora-reference','obsidian-glass','paper-light','neon-gradient','studio-split','zen-minimal']){
    await click('[aria-label="主题选项"]')
    await js(`(()=>{const e=document.querySelector('[aria-label="编辑主题来源"]');e.value='preset:builtin:${id}';e.dispatchEvent(new Event('change',{bubbles:true}))})()`)
    await sleep(600);await click('[data-creator-part="overview"]');await shot('03-preset-builtin-'+id)
    await click('[data-appearance-tone="yes"]');await shot('03-preset-builtin-'+id+'-dark')
    await click('[data-appearance-tone="yes"]')
  }
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before,'preset/tone preview wrote settings')
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,presetCount:7,bothTones:true,toneSettingsWrites:0,firstToneLabel:toneButton,settingsTheme:settings.theme},null,2))
}
