'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')

// Operates the original Workshop controls. The source keeps tracks visible while
// its loading state refreshes; only the explicit empty state removes them.
exports.run = async ({win, js, wait, sleep, file}) => {
  const click = async selector => {
    await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('Missing '+${JSON.stringify(selector)});e.click()})()`)
    await sleep(200)
  }
  const button = async label => {
    await js(`(()=>{const e=[...document.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(label)});if(!e)throw Error('Missing '+${JSON.stringify(label)});e.click()})()`)
    await sleep(250)
  }
  const close = async () => {
    if (await js('!!document.querySelector(".workshop-workspace:popover-open")')) await click('[data-workshop-context-close]')
  }
  const openLayers = async () => {
    await close();await click('[aria-label="主题选项"]');await button('高级工具');await button('图层与蒙版')
    await wait('document.querySelector(".workshop-workspace:popover-open")')
  }
  const edit = async (label,value) => {
    await js(`(()=>{const p=document.querySelector('.workshop-workspace:popover-open'),e=[...p.querySelectorAll('label')].find(l=>l.textContent.trim().startsWith(${JSON.stringify(label)}))?.querySelector('input,select');if(!e)throw Error('Missing field '+${JSON.stringify(label)});e.value=${JSON.stringify(String(value))};if(e.tagName!=='SELECT')e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))})()`)
    await sleep(100)
  }
  const select = async (label,value) => {
    await js(`(()=>{const e=document.querySelector('.workshop-workspace:popover-open [aria-label=${JSON.stringify(label)}]');if(!e)throw Error('Missing selector '+${JSON.stringify(label)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('change',{bubbles:true}))})()`)
    await sleep(160)
  }
  const states=[]
  const geometryOnly=process.env.TWILIGHT_GPUI_WORKSHOP_GEOMETRY==='1'
  await js('window.previewBoundary=true')
  await click('.appearance-btn');await wait('document.querySelector(".appearance-page")')
  const settingsWrites=await js('window.shellDiagnostics().calls["settings.update"]||0')
  for(const [surface,preview] of [['local.home','dashboard'],['local.library','library'],['streaming.home','streaming'],['streaming.library','streaming-list'],['settings','settings'],['player','player']]) {
    if(geometryOnly&&!['local.library','settings','player'].includes(surface))continue
    await openLayers();await edit('页面区域',surface);await button('＋ 渐变')
    for(const [label,value] of [['名称','状态图层'],['宽度',65],['高度',40],['横向位置',35],['纵向位置',31],['渐变起点','#ed177d'],['渐变终点','#2224cc'],['渐变角度',90]]) await edit(label,value)
    for(const state of geometryOnly?['normal']:['normal','empty','loading','selected','done','listening']) {
      // Reopen the selected layer's panel to set exactly the condition being tested.
      await openLayers();await edit('页面区域',surface)
      await button('◉ 状态图层')
      await edit('显示条件',['normal','selected'].includes(state)?'always':state)
      await close();await button('更多');await button('预览选项')
      await select('页面',preview);await select('预览状态',state);await close()
      await sleep(750)
      assert(!win.isVisible()&&!win.isFocused())
      const observation=await js(`(()=>{const f=document.querySelector('.appearance-window-preview iframe'),d=f?.contentDocument;if(!d)throw Error('No preview document');const s=d.querySelector('.appearance-preview-scene');const r=document.querySelector('.workshop-layer-selection')?.getBoundingClientRect();const geometry=Object.fromEntries(['.main-content','.song-list','.settings-preview-page','.song-list > .workshop-decoration','.settings-preview-page > .workshop-decoration','.player-bar > .workshop-decoration','.streaming-content','.music-home','.music-hero','.detail-stage','.stage-hero','.track-tools','.player-bar'].map(sel=>{const e=d.querySelector(sel);if(!e)return [sel,null];const b=e.getBoundingClientRect(),c=f.contentWindow.getComputedStyle(e);return [sel,{bounds:[b.x,b.y,b.width,b.height],padding:c.padding,gap:c.gap,color:c.color,background:c.backgroundColor,font:c.font,state:e.getAttribute('data-workshop-state'),classes:e.className,decorations:[...e.querySelectorAll(':scope > .workshop-decoration > div')].map(l=>f.contentWindow.getComputedStyle(l).display)}]}));return{surface:s.dataset.workshopSurface,state:s.dataset.workshopState,text:d.body.innerText,selection:r&&[r.x,r.y,r.width,r.height],tracks:d.querySelectorAll('.stage-row,.music-track,.song-row').length,geometry}})()`)
      assert.equal(observation.surface,preview);assert.equal(observation.state,state)
      if(surface!=='player')assert(observation.selection,`No selection for ${surface}/${state}`)
      const name=surface.replaceAll('.','-')+'-'+state
      fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
      fs.writeFileSync(file(name+'.json'),JSON.stringify(observation,null,2))
      states.push({surface,state,...observation})
    }
  }
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),settingsWrites)
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,states,settingsWrites:0},null,2))
}
