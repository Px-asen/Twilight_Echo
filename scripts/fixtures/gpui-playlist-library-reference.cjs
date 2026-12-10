'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const cards = require('./shelf-cards.json')
exports.seed = (tracks,profile) => {
  const lookup = new Map(tracks.map(t => [t.id,t]))
  lookup.set('shelf-missing',{...tracks[0],id:'shelf-missing',title:'旧盘录音',filePath:require('node:path').join(profile,'retired-folder','winter.wav'),fileName:'winter.wav'})
  return cards.map(({sourceLabel,...p})=>{
    const selected=p.trackIds.map(id=>lookup.get(id))
    const imported=p.kind==='imported'?{version:1,source:{kind:'file',label:sourceLabel},entries:selected.map((t,i)=>({entryId:'ext-'+i,position:i,original:{title:t.title,artist:t.artist},resolution:{state:'local',track:t}})),complete:true,importedAt:p.createdAt,generation:'shelf-fixture',membershipRevision:1}:undefined
    return {...p,kind:p.kind==='aggregate'?'aggregate':'manual',imported,trackSnapshots:Object.fromEntries(selected.map(t=>[t.id,t]))}
  })
}
exports.run=async({win,js,wait,sleep,file,saved,shot,click:inputClick})=>{
  let phase='start';const log=v=>{phase=v;fs.appendFileSync(file('shelf-trace.txt'),v+'\n')};const originalJs=js;js=async code=>{try{return await originalJs(code)}catch(e){throw Error(phase+': '+code.slice(0,200)+': '+e.message)}};
  const click=async(sel)=>{log('click '+sel);if(sel.startsWith('.side-menu')){await js(`document.querySelector(${JSON.stringify(sel)}).click()`);await sleep(180)}else await inputClick(sel)}
  const byName=name=>'.playlist-card[data-qa-name="'+name+'"]'
  const align=async()=>{await js('document.querySelectorAll(".playlist-card").forEach(c=>c.dataset.qaName=c.querySelector(".card-copy strong").textContent)')}
  const names=()=>js('Array.from(document.querySelectorAll(".playlist-card .card-copy strong"),e=>e.textContent)')
  const state=async(name)=>{await align();await shot(name);const value=await js(`(()=>{const css=s=>{const e=document.querySelector(s);if(!e)return null;const b=e.getBoundingClientRect(),c=getComputedStyle(e);return {x:b.x,y:b.y,w:b.width,h:b.height,fg:c.color,bg:c.backgroundColor,radius:c.borderRadius,shadow:c.boxShadow}};return{appColor:getComputedStyle(document.documentElement).getPropertyValue('--te-app-bg'),baseColor:getComputedStyle(document.documentElement).getPropertyValue('--te-local-bg'),wallpaper:css('.app-background-layer'),scene:css('.app-shell'),preset:document.documentElement.dataset.tePresetLayout,bodyAttrs:document.body.className,shellBg:getComputedStyle(document.querySelector('.app-shell-content'),'::before').backgroundColor,mainBg:getComputedStyle(document.querySelector('.main-content'),'::before').backgroundColor,cards:Array.from(document.querySelectorAll('.playlist-card'),e=>({name:e.querySelector('strong').textContent,kind:e.querySelector('.card-kind').textContent.trim(),summary:e.querySelector('small').textContent.trim(),pin:e.querySelector('[aria-label="置顶"],[aria-label="取消置顶"]')?.getAttribute('aria-label'),delete:!!e.querySelector('[aria-label="删除歌单"]')})),page:css('.playlist-library'),header:css('.library-header'),card:css('.playlist-card'),cover:css('.card-cover'),search:css('.library-toolbar label'),main:css('.main-content'),canvas:css('.app-shell-content'),body:getComputedStyle(document.body).backgroundColor}})()`);fs.writeFileSync(file(name+'-shelf.json'),JSON.stringify(value,null,2));return value}
  const filter=async txt=>{
    await click('[aria-label="搜索歌单"]')
    await js(`document.querySelector('[aria-label="搜索歌单"]').select()`)
    if(txt) await win.webContents.debugger.sendCommand('Input.insertText',{text:txt})
    else {await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type:'keyDown',key:'Backspace',code:'Backspace',windowsVirtualKeyCode:8});await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type:'keyUp',key:'Backspace',code:'Backspace',windowsVirtualKeyCode:8})}
    await sleep(150)
  }
  await js(`(()=>{const b=document.querySelector('.menu-btn');if(b.getAttribute('aria-expanded')!=='true')b.click()})()`)
  await js(`(()=>{const b=document.querySelector('.side-menu button[title="音乐库"]');if(b.getAttribute('aria-expanded')!=='true')b.click()})()`)
  await wait('!!document.querySelector(\'.side-menu [data-page-id="playlists"]\')');await click('.side-menu [data-page-id="playlists"]');await wait('document.querySelectorAll(".playlist-card").length===4')
  const initial=['冬夜采样','我收藏的音乐','电台拾音','夜车录音']
  assert.deepEqual(await names(),initial)
  await state('shelf-all')
  for(const [text,expected,name] of [[' 夜车 ',['夜车录音'],'shelf-search-name'],['聚合',['冬夜采样'],'shelf-search-kind'],['m3u',['电台拾音'],'shelf-search-source'],['__无此歌单__',[],'shelf-search-empty']]){
     await filter(text);assert.deepEqual(await names(),expected);await state(name)
  }
  await filter('');await align()
  await click(byName('冬夜采样')+' [aria-label="取消置顶"]');await wait('!!document.querySelector(\'.playlist-card [aria-label="置顶"]\')');await state('shelf-unpinned')
  await click(byName('冬夜采样')+' [aria-label="置顶"]');await wait('!!document.querySelector(\'.playlist-card [aria-label="取消置顶"]\')');await state('shelf-pinned')
  await click(byName('夜车录音')+' .card-open');await wait('!!document.querySelector(\'[aria-label="重新定位缺失文件"]\')');await wait('document.querySelectorAll(".track-row").length===1');assert((await js('document.querySelector(".track-row").innerText')).includes('01 · Daybreak'));assert(!(await js('document.querySelector(".track-row").innerText')).includes('旧盘录音'));await shot('shelf-manual-repair-entry')
  await click('.side-menu [data-page-id="playlists"]');await wait('document.querySelectorAll(".playlist-card").length===4');await align()
  log("begin confirm");await win.webContents.debugger.sendCommand('Page.enable')
  const confirms=[]
  const confirm=async(name,accept)=>{
    log("confirm "+name+" "+accept);let timer
    const received=new Promise((res,rej)=>{const listen=async(_,method,p)=>{if(method!=='Page.javascriptDialogOpening')return;win.webContents.debugger.off('message',listen);clearTimeout(timer);try{assert.equal(p.type,'confirm');confirms.push({name,message:p.message,accept});await win.webContents.debugger.sendCommand('Page.handleJavaScriptDialog',{accept});res()}catch(e){rej(e)}};win.webContents.debugger.on('message',listen);timer=setTimeout(()=>{win.webContents.debugger.off('message',listen);rej(Error('confirmation not presented'))},7000)})
    await js(`(()=>{setTimeout(()=>document.querySelector(${JSON.stringify(byName(name)+' [aria-label="删除歌单"]')}).click(),0);return true})()`);await received;await sleep(300);await align()
  }
  await confirm('夜车录音',false);assert.equal((await names()).length,4);await state('shelf-delete-cancelled')
  await confirm('我收藏的音乐',true);assert((await names()).includes('我收藏的音乐'));await state('shelf-favorite-protected')
  await confirm('电台拾音',true);await wait('document.querySelectorAll(".playlist-card").length===3');await state('shelf-deleted')
  fs.writeFileSync(file('shelf-result.json'),JSON.stringify({passed:true,initial,confirms,final:await names(),persisted:saved(),hidden:!win.isVisible()&&!win.isFocused()},null,2))
}
