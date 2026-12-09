'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.exercise=async({win,js,wait,sleep,file,saved,tracks})=>{
  const candidates=JSON.parse(fs.readFileSync(file('playlist-css-cases.json'),'utf8'))
  const item=candidates.find(item=>item.name==='manual-row-height')
  assert(item,'UI-saved row-height case absent')
  assert.equal(item.project?.css,item.css,'UI-saved row-height project absent')
  const before=saved(),records=[]
  fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:false},null,2))
  await js('(()=>{'+fs.readFileSync(file('playlist-trial.js'),'utf8')+';return true})()')
  win.webContents.debugger.attach('1.3')
  await win.webContents.debugger.sendCommand('Emulation.setFocusEmulationEnabled',{enabled:true})
  const click=async selector=>{
    const p=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing control');const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
    for(const type of ['mouseMoved','mousePressed','mouseReleased'])await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent',{type,...p,button:type==='mouseMoved'?'none':'left',clickCount:type==='mouseMoved'?0:1})
    await sleep(250)
  }
  await js(`(()=>{const menu=document.querySelector('.menu-btn');if(menu.getAttribute('aria-expanded')!=='true')menu.click();const library=document.querySelector('.side-menu button[title="音乐库"]');if(library?.getAttribute('aria-expanded')!=='true')library?.click()})()`)
  await wait('document.querySelector(\'.side-menu [data-page-id="playlists"]\')')
  await js('document.querySelector(\'.side-menu [data-page-id="playlists"]\').click()')
  await wait('document.querySelector(\'[aria-label="打开Manual selection"]\')')
  await click('[aria-label="打开Manual selection"]')
  await wait('document.querySelectorAll(".track-row").length>3')
  if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await js('document.querySelector(".menu-btn").click()')
  win.setContentSize(1180,900);await sleep(250)
  await js('window.playlistTrial.start('+JSON.stringify(item.project)+',"pureWhite")')
  const describe=()=>{
    const desc=e=>{const r=e.getBoundingClientRect(),s=getComputedStyle(e);return{classes:e.className,text:e.textContent.trim(),rect:[r.x,r.y,r.width,r.height],height:s.height,background:s.backgroundColor,color:s.color,font:s.fontSize,lineHeight:s.lineHeight}}
    const root=document.querySelector('.song-list')
    return{viewport:[innerWidth,innerHeight],rootRect:desc(root).rect,barMode:document.querySelector('[data-te-playbar-mode]')?.dataset.tePlaybarMode,scrollTop:root.scrollTop,scrollHeight:root.scrollHeight,clientHeight:root.clientHeight,rows:[...document.querySelectorAll('.track-row')].map(e=>({...desc(e),index:e.querySelector('.col-index')?.textContent.trim(),label:e.getAttribute('aria-label'),selected:e.getAttribute('aria-selected')})),spacers:[...document.querySelectorAll('.track-table tbody>tr:not(.track-row)')].map(desc),selection:document.querySelector('.selection-toolbar')?.textContent.trim(),trial:!!document.getElementById('workshop-trial')}
  }
  const capture=async name=>{
    await sleep(400);assert(!win.isVisible()&&!win.isFocused())
    const state=await js('('+describe.toString()+')()')
    records.push({name,state,project:item.project})
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2))
    fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:false},null,2))
    assert(state.trial);assert(state.rows.length);assert.equal(state.barMode,'compact')
    assert(state.rows.every(row=>Math.abs(row.rect[3]-84)<1),'actual authored row height differs')
    for(let i=1;i<state.rows.length;i++)assert(state.rows[i].rect[1]>=state.rows[i-1].rect[1]+state.rows[i-1].rect[3]-.5,'virtual rows overlap')
    return state
  }
  const fullyVisible=(state,row)=>row.rect[1]>=Math.max(0,state.rootRect[1])-.5&&row.rect[1]+row.rect[3]<=Math.min(state.viewport[1],state.rootRect[1]+state.rootRect[3])+.5
  await js('document.querySelector(".song-list").scrollTop=0');const top=await capture('manual-height-top')
  assert(top.rows.some(row=>row.text.includes('001 · Tide')&&fullyVisible(top,row)),'first actual member is not fully visible')
  await js('(()=>{const root=document.querySelector(".song-list");root.scrollTop=root.scrollHeight;root.dispatchEvent(new Event("scroll"))})()')
  const bottom=await capture('manual-height-bottom')
  assert(bottom.rows.some(row=>row.text.includes('408 · Tide')&&fullyVisible(bottom,row)),'last actual member cannot be scrolled fully into view')
  await js('document.querySelector(".song-list").scrollTop=0');await sleep(300)
  await js('document.querySelector(".track-row").focus()')
  for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:' ',code:'Space',windowsVirtualKeyCode:32})
  const selection=await capture('manual-height-selection')
  assert(selection.selection&&selection.rows.some(row=>row.selected==='true'),'Space did not select a real row')
  await js('window.playlistTrial.stop()')
  assert.deepEqual(saved(),before,'row-height test changed playlist persistence')
  assert.equal(saved().data.find(playlist=>playlist.id==='source').trackIds.length,408)
  assert.equal(tracks.length,408)
  fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:true,hidden:true,persistenceReadback:true,members:408,method:'Original 408-member Core repository; UI-saved row-height project compiled by original createWorkshopTrial; actual first/last virtual rows and selection'},null,2))
}
