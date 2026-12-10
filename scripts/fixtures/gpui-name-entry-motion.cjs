'use strict'
const assert=require('node:assert/strict')
const fs=require('node:fs')
module.exports=async({win,js,wait,sleep,file,click})=>{
  const group='.side-menu button[title="音乐库"]', shelf='.side-menu [data-page-id="playlists"]'
  // Bootstrap the shelf through its actual nav component even in the offscreen host.
  // Only the name editor is under test; the modal and all text edits take real input.
  await js("(()=>{const e=document.querySelector("+JSON.stringify(group)+");if(e?.getAttribute('aria-expanded')!=='true')e?.click()})()")
  await wait('document.querySelector('+JSON.stringify(shelf)+')');await sleep(250)
  await js('document.querySelector('+JSON.stringify(shelf)+').click()')
  await wait('document.querySelector(".library-actions button:has(.pi-sitemap)")')
  await sleep(280);await click('.library-actions button:has(.pi-sitemap)')
  const input='input[aria-label="聚合歌单名称"]'
  await wait('document.querySelector('+JSON.stringify(input)+')');await sleep(310)
  await click(input);await wait('document.activeElement.matches('+JSON.stringify(input)+')')
  const clip=await js("(()=>{const r=document.activeElement.parentElement.getBoundingClientRect();return {x:Math.floor(r.x)-2,y:Math.floor(r.y)-8,width:Math.ceil(r.width)+4,height:Math.ceil(r.height)+16}})()")
  async function sample(name,act){
    await js("(()=>{window.nameFrames=[];const t=performance.now();const frame=()=>{const chars=[...document.querySelectorAll('.ai-char')];window.nameFrames.push({ms:performance.now()-t,value:document.activeElement.value,chars:chars.map(c=>{const s=getComputedStyle(c),m=new DOMMatrix(s.transform);return {c:c.textContent,x:m.m41,y:m.m42,scale:m.a,a:+s.opacity}})});if(performance.now()-t<550)requestAnimationFrame(frame)};requestAnimationFrame(frame);return true})()")
    await act()
    const shots=[];const start=performance.now();do{const f='name-'+name+'-'+String(shots.length).padStart(2,'0')+'.png';fs.writeFileSync(file(f),(await win.webContents.capturePage(clip)).toPNG());shots.push({file:f,ms:performance.now()-start});await sleep(7)}while(performance.now()-start<570)
    const frames=await js('window.nameFrames');fs.writeFileSync(file('name-'+name+'.json'),JSON.stringify({frames,shots},null,2));return frames
  }
  const key=keyCode=>{win.webContents.sendInputEvent({type:'keyDown',keyCode});win.webContents.sendInputEvent({type:'keyUp',keyCode})}
  let frames=await sample('add',()=>win.webContents.insertText('AXe\u0301'))
  assert(frames.some(f=>f.chars.length===3 && f.chars.some(c=>c.a>0 && c.a<1)))
  key('Home');key('Right');await sleep(35)
  frames=await sample('middle',()=>win.webContents.insertText('👩‍👩‍👦'))
  assert(frames.at(-1).value==='A👩‍👩‍👦Xe\u0301' && frames.at(-1).chars.length===4)
  frames=await sample('delete',async()=>key('Backspace'));assert(frames.at(-1).value==='AXe\u0301')
  await js('document.activeElement.select()');frames=await sample('long',()=>win.webContents.insertText('界'.repeat(61)))
  assert(frames.at(-1).value.length===61 && frames.at(-1).chars.length===0)
}
