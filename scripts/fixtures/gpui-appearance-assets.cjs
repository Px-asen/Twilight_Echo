'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async ({win,js,wait,sleep,file})=>{
  const click=async selector=>{
    await js(`(()=>{let e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});e.click()})()`);await sleep(400)
  }
  const byText=async text=>{
    await js(`(()=>{const e=[...document.querySelectorAll('.appearance-page button,.appearance-page summary')].find(e=>!!e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing '+${JSON.stringify(text)});e.click()})()`);await sleep(450)
  }
  const shot=async name=>{
    await sleep(550);assert(!win.isVisible()&&!win.isFocused())
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    const state=await js(`(()=>({text:document.querySelector('.appearance-page').innerText,inputs:[...document.querySelectorAll('.appearance-page input[type=file]')].map(x=>x.getAttribute('aria-label')),images:[...document.querySelectorAll('img')].map(x=>({src:x.currentSrc,w:x.naturalWidth,h:x.naturalHeight})).filter(x=>x.src.includes('probe.png')),diagnostics:window.shellDiagnostics()}))()`)
    state.frames=await js(`[...document.querySelectorAll('iframe')].map(frame=>{const doc=frame.contentDocument;if(!doc)return null;const pick=e=>{const cs=e.ownerDocument.defaultView.getComputedStyle(e);return{tag:e.tagName,cls:e.className,skin:e.getAttribute('data-te-appearance-skin'),style:e.getAttribute('style'),image:cs.backgroundImage,paint:cs.display,visibility:cs.visibility,position:cs.position,bounds:[e.offsetWidth,e.offsetHeight]}};return{root:doc.documentElement.dataset,items:[...doc.querySelectorAll('[data-te-appearance-skin],[data-preview-module="background"],.appearance-window-background,.te-appearance-skin-overflow,.app-shell-content,.main-content')].slice(0,32).map(pick)}})`)
    fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));return state
  }
  try {
    await js('window.previewBoundary=true');await click('.appearance-btn')
    await wait('document.querySelector(".appearance-page")');await click('[aria-label="主题选项"]');await byText('主题属性与历史')
    // The native workflow confirms a change to Paper Light before duplicating/discarding the draft.
    // Compare its imported assets with the same source preset on this side as well.
    if(!process.env.TWILIGHT_GPUI_ASSET_DEFAULT){
      await click('[aria-label="主题选项"]')
      await js(`(()=>{const s=document.querySelector('[aria-label="编辑主题来源"]');s.value='preset:builtin:paper-light';s.dispatchEvent(new Event('change',{bubbles:true}));return true})()`);await sleep(600)
      await wait('document.querySelector(".appearance-page").innerText.includes("Sound Field")')
      if(await js('document.querySelector(\'[aria-label="主题选项"]\').closest("details").open'))await click('[aria-label="主题选项"]')
    }
    await click('[data-creator-part="navigation"]');await byText('图标')
    await wait('document.querySelector("[data-icon-upload]")')
    const selected=await js(`(()=>{const s=[...document.querySelectorAll('select')].find(s=>[...s.options].some(o=>o.value==='navigation.home'));if(!s)return false;s.value='navigation.home';s.dispatchEvent(new Event('change',{bubbles:true}));return true})()`)
    assert(selected,'missing navigation.home');await sleep(250);await click('[data-icon-upload]')
    await wait('(window.shellDiagnostics().calls["themes.importAsset"] || 0)>0')
    await shot('12-icon-panel')
    await click('[data-creator-part="inner-panel"]');await click('[data-creator-part="navigation"]')
    await shot('12-custom-icon')
    await click('[data-creator-part="inner-panel"]');await byText('背景皮肤')
    await wait('document.querySelector(`input[aria-label="上传背景皮肤"]`)')
    const bytes=fs.readFileSync(file('probe.png')).toString('base64')
    await js(`(()=>{const f=new File([Uint8Array.from(atob(${JSON.stringify(bytes)}),c=>c.charCodeAt(0))],'probe.png',{type:'image/png'}),dt=new DataTransfer();dt.items.add(f);const e=document.querySelector('input[aria-label="上传背景皮肤"]');e.files=dt.files;e.dispatchEvent(new Event('change',{bubbles:true}));return true})()`)
    await wait('(window.shellDiagnostics().calls["settings.importBackgroundImage"] || 0)>0')
    await shot('13-skin-panel')
    await click('[data-creator-part="overview"]');await click('[data-creator-part="inner-panel"]')
    const state=await shot('13-custom-skin')
    fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,importedIcon:true,importedSkin:true,calls:state.diagnostics.calls},null,2))
  }catch(error){await shot('failed');throw error}
}
