'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async({win,js,wait,sleep,file})=>{
 const css="html:root[data-theme='pureWhite'] { --te-app-bg: #c9e79d !important; } html:root[data-theme='dark'] { --te-app-bg: #24363a !important; } .unmapped-native-check { letter-spacing: 3px; --te-app-bg: #ff0101 !important; }"
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});e.click()})()`);await sleep(250)}
 const button=async text=>{await js(`(()=>{const e=[...document.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing '+${JSON.stringify(text)});e.click()})()`);await sleep(300)}
 const shot=async name=>{
   await sleep(450);assert(!win.isVisible()&&!win.isFocused())
   fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
   const state=await js(`(()=>({text:document.body.innerText,trial:!!document.querySelector('#workshop-trial'),rootColor:getComputedStyle(document.documentElement).getPropertyValue('--te-app-bg'),surfaces:[...document.elementsFromPoint(110,190)].map(e=>({name:e.tagName+'.'+e.className,color:getComputedStyle(e).backgroundColor,image:getComputedStyle(e).backgroundImage})),selection:(()=>{let r=document.querySelector('.workshop-layer-selection')?.getBoundingClientRect(); return r&&[r.x,r.y,r.width,r.height]})(),labels:[...document.querySelectorAll('.workshop-workspace:popover-open label')].map(e=>e.textContent.trim()),diag:window.shellDiagnostics()}))()`)
   fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));return state
 }
 const open=async tool=>{await click('[aria-label="主题选项"]');await button('高级工具');await button(tool);await wait('document.querySelector(".workshop-workspace:popover-open")')}
 const edit=async(label,value,group)=>{
  await js(`(()=>{const panel=document.querySelector('.workshop-workspace:popover-open');const region=${JSON.stringify(group||'')}?[...panel.querySelectorAll('fieldset')].find(f=>f.querySelector('legend')?.textContent===${JSON.stringify(group||'')}):panel;const e=[...region.querySelectorAll('label')].find(l=>l.textContent.trim().startsWith(${JSON.stringify(label)}))?.querySelector('input,select');if(!e)throw Error('missing '+${JSON.stringify(label)});e.value=${JSON.stringify(String(value))};e.dispatchEvent(new Event(e.tagName==='SELECT'?'change':'input',{bubbles:true}));})()`);await sleep(95)
 }
 try{
    await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")')
    const original=await js('getComputedStyle(document.documentElement).getPropertyValue("--te-app-bg").trim()')
    await open('图层与蒙版');await edit('页面区域','local.home');await button('＋ 渐变')
    for(const [key,value] of [['宽度',65],['高度',40],['横向位置',35],['纵向位置',31],['渐变起点','#ed177d'],['渐变终点','#2224cc'],['渐变角度',90],['蒙版颜色','#16e0a4'],['蒙版强度',0.2]])await edit(key,value)
    await edit('左',5,'非破坏性裁剪');await edit('右',14,'四边淡化');await sleep(750);await shot('01-layer-properties')
    await click('[data-workshop-context-close]');await shot('02-layer-preview')
    await open('自定义 CSS')
    await js(`(()=>{let e=document.querySelector('.workshop-workspace:popover-open textarea[aria-label="高级 CSS"]');e.value=${JSON.stringify(css)};e.dispatchEvent(new Event('input',{bubbles:true}))})()`)
    await sleep(1200);await click('[data-workshop-context-close]')
    await button('整窗试用');await wait('document.getElementById("workshop-trial")')
    const trial=await shot('03-trial-active');assert.equal(trial.rootColor.trim(),'#c9e79d')
    await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")')
    const restored=await shot('04-trial-closed');assert.equal(restored.rootColor.trim(),original)
    const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-'))
    const folder=file(profile+'/appearance-workshop')
    const docs=fs.readdirSync(folder).filter(n=>n.endsWith('.json')&&!n.endsWith('.applied.json')).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n)))
    const project=docs.find(p=>p.css===css);assert(project);const layer=project.layers.pureWhite['local.home'][0]
    assert.equal(layer.width,65);assert.equal(layer.crop.left,5);assert.equal(layer.fade.right,14);assert.equal(layer.maskOpacity,0.2)
    fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,original,trial:trial.rootColor.trim(),restored:restored.rootColor.trim(),layer,css:project.css,revision:project.revision},null,2))
 }catch(e){await shot('failure');throw e}
}
