'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.exercise=async({js,sleep,win,file})=>{
  win.webContents.setFrameRate(60)
  await js('window.noticeFixture.clear()')
  const rows=()=>js(`[...document.querySelectorAll('.app-notice')].map(e=>{const r=e.getBoundingClientRect(),s=getComputedStyle(e),m=new DOMMatrix(s.transform);return {message:e.querySelector('.notice-message').textContent,bounds:[r.x,r.y,r.width,r.height],pose:[m.e,m.f,Number(s.opacity)],inert:e.inert}})`)
  const shot=async(name,start)=>{
    const frames=[]
    do{const view=await rows();const img=await win.webContents.capturePage();frames.push({rows:view,img,ms:performance.now()-start});await sleep(9)}while(performance.now()-start<520)
    const output=frames.map(({rows,img,ms},i)=>{const f=name+'-'+String(i).padStart(2,'0')+'.png';fs.writeFileSync(file(f),img.toPNG());return {rows,ms,file:f}})
    fs.writeFileSync(file(name+'.json'),JSON.stringify(output,null,2));return output
  }
  const click=async(message,selector)=>{
    const [x,y]=await js(`(()=>{const e=[...document.querySelectorAll('.app-notice')].find(n=>n.querySelector('.notice-message').textContent===${JSON.stringify(message)}).querySelector(${JSON.stringify(selector)});const r=e.getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()`)
    for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  let t=performance.now()
  await js('window.noticeFixture.push()')
  const enter=await shot('insert',t);assert.equal(enter.at(-1).rows.length,3)
  fs.writeFileSync(file('styles.json'),JSON.stringify(await js(`(()=>Object.fromEntries(['.app-notice','.notice-symbol','.notice-content','.notice-label','.notice-message','.notice-action','.notice-icon-button'].map(k=>{const e=document.querySelector(k),s=getComputedStyle(e),r=e.getBoundingClientRect();return[k,{color:s.color,background:s.backgroundColor,font:s.font,lineHeight:s.lineHeight,border:s.borderColor,head:[r.x,r.y],size:[r.width,r.height],surface:s.getPropertyValue('--notice-surface'),text:s.getPropertyValue('--notice-text')}] })))()`),null,2))
  t=performance.now();await click('歌曲已加入播放队列','.notice-icon-button');const reflow=await shot('reflow',t)
  assert(reflow.some(a=>a.rows.some(n=>n.inert))&&reflow.some(a=>a.rows.some(n=>n.message==='歌单导出完成'&&n.pose[1]>0.5)))
  t=performance.now();await click('歌单导出完成','.notice-action');await shot('action',t);assert.equal(await js('window.noticeFixture.runs'),1)
  t=performance.now();await click('找不到部分本地文件','.notice-icon-button');const last=await shot('last',t)
  assert(last.some(a=>a.rows.some(n=>n.inert&&n.pose[2]>0&&n.pose[2]<1)) && !last.at(-1).rows.length)
}
