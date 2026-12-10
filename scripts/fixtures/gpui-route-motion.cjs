'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
exports.exercise = async ({win,js,wait,sleep,file,settings,settingsSnapshot})=>{
  win.setContentSize(1040,720)
  win.webContents.setFrameRate(60)
  const click=async selector=>{
    const [x,y]=await js('(()=>{const r=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()')
    for(const type of ['mouseMove','mouseDown','mouseUp']) win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  await wait('document.querySelector(".side-menu")')
  if(!await js('document.querySelector(".side-menu").classList.contains("open")'))await click('.title-bar .menu-btn')
  await sleep(500)
  const artwork=await js(`(()=>Object.fromEntries(['.online-hero','.online-record-stage','.online-record','.online-record span','.online-record-sleeve','.online-record-sleeve > i','.online-record-caption'].map(q=>{const el=document.querySelector(q);if(!el)return[q,null];const r=el.getBoundingClientRect(),s=getComputedStyle(el);return[q,{rect:[r.x,r.y,r.width,r.height],color:s.color,bg:s.backgroundColor,image:s.backgroundImage,origin:s.transformOrigin,transform:s.transform,card:s.getPropertyValue('--te-card-bg'),paper:s.getPropertyValue('--te-card-bg-solid'),accent:s.getPropertyValue('--online-accent'),ink:s.getPropertyValue('--online-ink'),icon:s.fontSize}]})))()`)
  fs.writeFileSync(file('record-style.json'),JSON.stringify(artwork,null,2))
  fs.writeFileSync(file('initial-home.png'),(await win.webContents.capturePage()).toPNG())
  const vertical=[['down','search','full'],['up','local-home','full'],['reduced','search','reduced'],['off','local-home','off']]
  const history=[['internal-link','radio','full'],['back','local-home','full'],['forward','radio','full']]
  const cases=process.env.TWILIGHT_GPUI_HISTORY_ONLY ? history : [...vertical,...history]
  if(!process.env.TWILIGHT_GPUI_REORDER_ONLY) for(const [name,page,mode] of cases){
    settings.motionPreference=mode
    await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')')
    await wait('document.documentElement.dataset.teMotion==='+JSON.stringify(mode))
    await js(`(()=>{window.motionFrames=[];const start=performance.now();function tick(){const s=[...document.querySelectorAll('[data-motion-phase]')].map(e=>{const css=getComputedStyle(e),m=new DOMMatrix(css.transform);return{name:e.dataset.motionSurface,phase:e.dataset.motionPhase,class:e.className,opacity:+css.opacity,x:m.m41,y:m.m42,inert:e.inert,duration:e.getAnimations()[0]?.effect.getTiming().duration}});window.motionFrames.push({ms:performance.now()-start,s});if(performance.now()-start<580)requestAnimationFrame(tick)}requestAnimationFrame(tick);return true})()`)
    if(name==='internal-link') await click('.online-shortcuts button:has(.pi-microphone)')
    else if(name==='back') await click('.title-bar .back-btn')
    else if(name==='forward') await js("window.dispatchEvent(new MouseEvent('mouseup',{bubbles:true,cancelable:true,button:4}))")
    else await click('[data-page-id="'+page+'"]')
    const shots=[],start=performance.now()
    do{
      const img=await win.webContents.capturePage()
      const entry={file:name+'-'+String(shots.length).padStart(2,'0')+'.png',ms:performance.now()-start}
      fs.writeFileSync(file(entry.file),img.toPNG());shots.push(entry)
      await sleep(6)
    }while(performance.now()-start<640)
    const frames=await js('window.motionFrames')
    fs.writeFileSync(file(name+'.json'),JSON.stringify({frames,shots},null,2))
    const motions=frames.flatMap(f=>f.s)
    if(name==='off')assert(!motions.some(p=>p.opacity>0 && p.opacity<1))
    else {
      assert(motions.some(p=>p.phase==='enter' && p.opacity>0.01 && p.opacity<0.99),name+' missing entry')
      if(name==='back'||name==='forward')assert(motions.some(p=>p.phase==='enter' && p.name==='page-'+name && Math.sign(p.x)===(name==='forward'?1:-1)),name+' wrong history direction')
      else if(mode==='full')assert(motions.some(p=>p.phase==='enter' && Math.sign(p.y)===(name==='up'?-1:1)),name+' wrong direction')
      else assert(motions.every(p=>p.x===0&&p.y===0))
    }
  }
  if(process.env.TWILIGHT_GPUI_HISTORY_ONLY)return
  settings.motionPreference='full'
  await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')')
  await wait('document.documentElement.dataset.teMotion==="full"')
  await click('button[aria-label="编辑页面"]')
  await wait('document.querySelector(".navigation-page-row .drag-handle")')
  await sleep(280)
  const rects=await js(`[...document.querySelectorAll('.navigation-page-row')].slice(0,3).map(row=>{const r=row.querySelector('.drag-handle').getBoundingClientRect();return{id:row.dataset.reorderId,x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})`)
  const [first,,third]=rects
  const send=(type,p,held)=>win.webContents.sendInputEvent({type,x:p.x,y:p.y,...(type==='mouseMove'?{}:{button:'left',clickCount:1}),modifiers:held?['leftButtonDown']:[]})
  const trace=[]
  const record=async name=>{
    const rows=await js(`[...document.querySelectorAll('.navigation-page-row')].slice(0,4).map(e=>{const r=e.getBoundingClientRect(),v=getComputedStyle(e),m=new DOMMatrix(v.transform);return{id:e.dataset.reorderId,y:r.y,dy:m.m42,alpha:+v.opacity,held:e.classList.contains('dragging'),over:e.classList.contains('over'),handle:new DOMMatrix(getComputedStyle(e.querySelector('.drag-handle')).transform).m42}})`)
    fs.writeFileSync(file('reorder-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
    trace.push({name,rows});fs.writeFileSync(file('reorder.json'),JSON.stringify(trace,null,2));return rows
  }
  await record('initial')
  for(const stage of ['cancel','drop']){
    send('mouseMove',first,false);send('mouseDown',first,true);await sleep(32);send('mouseMove',third,true)
    const early=await record(stage+'-early');await sleep(140);const late=await record(stage+'-late')
    assert(late[0].held && late[0].id===first.id && Math.abs(late[1].dy)<0.5 && late[2].over && Math.abs(late[0].handle)>10, JSON.stringify({first,third,early,late}))
    if(stage==='cancel') {win.webContents.sendInputEvent({type:'keyDown',keyCode:'Escape'});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Escape'})}
    send('mouseUp',third,false);if(stage==='drop'){await sleep(26);const m=await record('drop-settling');assert(m.some(r=>Math.abs(r.dy)>1),'missing slot-to-slot settlement')}await sleep(320)
    if(stage==='cancel'){assert(await js('!document.querySelector(".navigation-page-row")'));await click('button[aria-label="编辑页面"]');await wait('document.querySelector(".navigation-page-row")');await sleep(200)}
    const settled=await record(stage+'-settled');assert.equal(settled[stage==='cancel'?0:2].id,first.id)
  }
  fs.writeFileSync(file('reorder.json'),JSON.stringify(trace,null,2))

}
