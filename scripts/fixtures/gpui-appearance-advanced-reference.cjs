'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async({win,js,wait,sleep,file})=>{
  const click=async(selector)=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});e.click()})()`);await sleep(600)}
  const byText=async(selector,text)=>{await js(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing '+${JSON.stringify(text)});e.click()})()`);await sleep(750)}
  const shot=async(name)=>{
    await sleep(350);assert(!win.isVisible()&&!win.isFocused())
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    const state=await js(`(()=>{const p=document.querySelector('.appearance-page');const rect=e=>{const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]};return{text:p.innerText,dialogs:[...document.querySelectorAll('.workshop-workspace')].map(e=>({open:e.matches(':popover-open'),rect:rect(e),text:e.innerText})),diagnostics:window.shellDiagnostics()}})()`)
    fs.writeFileSync(file(name+'.json'),JSON.stringify({hidden:true,...state},null,2))
  }
  await js('window.previewBoundary=true')
  await click('.appearance-btn');await wait('document.querySelector(".appearance-page")')
  const before=await js('window.shellDiagnostics().calls["settings.update"]||0')
  let index=0
  for(const tool of ['项目与发布','图层与蒙版','素材与字体文件','参数设计','自定义 CSS','部件背景皮肤']){
    await click('[aria-label="主题选项"]')
    await byText('.appearance-theme-options summary','高级工具')
    await byText('.appearance-advanced-tools button',tool)
    await wait('document.querySelector(".workshop-workspace:popover-open")',30000)
    await shot(String(index++).padStart(2,'0')+'-'+['project','layers','assets','parameters','css','skin'][index-1])
    await click('[data-workshop-context-close]')
  }
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before,'advanced editing wrote daily settings')
  const diagnostics=await js('window.shellDiagnostics()')
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,tools:6,settingsWrites:0,diagnostics},null,2))
}
