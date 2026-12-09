'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async({win,js,wait,sleep,file,settings})=>{
 const daily=JSON.stringify(settings),states=[]
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(250)}
 const button=async text=>{await js(`(()=>{const e=[...document.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(text)});if(!e||e.disabled)throw Error('missing button '+${JSON.stringify(text)});e.click()})()`);await sleep(250)}
 const group=async value=>{await js(`(()=>{const e=document.querySelector('[aria-label="调整分组"]');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('change',{bubbles:true}))})()`);await sleep(400)}
 const shot=async name=>{
  assert(!win.isVisible()&&!win.isFocused())
  const state=await js(`(()=>{const p=document.querySelector('.workshop-workspace:popover-open'),g=p?.querySelector('[aria-label="调整分组"]');return{name:${JSON.stringify(name)},contextPresent:!!g,group:g?.value,searchPresent:!!p?.querySelector('[aria-label="搜索参数"]'),paletteCount:p?.querySelectorAll('.workshop-palette button').length,text:p?.innerText}})()`)
  fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));states.push(state)
 }
 await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');const before=await js('window.shellDiagnostics().calls["settings.update"]||0')
 await click('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await wait('document.querySelector(".workshop-workspace:popover-open")')
 await click('[data-workshop-context-close]');await click('[data-creator-part="navigation"]');await button('更多')
 await group('高级 CSS');await shot('professional-css-entered')
 await group('配色');await shot('professional-return-to-color')
 assert(states.every(s=>s.contextPresent));assert.equal(states[1].paletteCount,16);assert(states[1].searchPresent)
 assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before);assert.equal(JSON.stringify(settings),daily)
 fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,states,settingsUnchanged:true,settingsWrites:0,checks:{professionalContextRetained:true,ordinaryGroupReturned:true}},null,2))
}
