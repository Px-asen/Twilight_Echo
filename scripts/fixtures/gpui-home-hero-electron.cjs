'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.create=(stage)=>{
  const taking=stage==='hero-auto'||stage==='hero-hidden',trace=[]
  const host={
    seq:0,bar:{mode:stage==='hero-auto'?'mini':'standard',modeSource:'user',visibility:stage==='hero-visible'?'visible':stage.startsWith('hero-auto')?'autoHide':'hidden'},
    handles:n=>['playback.next','playback.previous','playback.seek'].includes(n),
    async command(n,p,{queue,tracks,playback,win,snap}){
      if(n==='playback.seek'){playback.position=playback.positionSeconds=playback.positionSec=p.position}
      else{queue.index=(queue.index+(n==='playback.next'?1:11))%12;queue.occurrenceId='occ-'+tracks[queue.index].id;playback.duration=playback.durationSeconds=tracks[queue.index].duration;playback.position=playback.positionSeconds=playback.positionSec=0;}
      trace.push({command:n,p,index:queue.index,track:tracks[queue.index].id,duration:playback.duration})
      host.seq++;
      await win.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(snap())+')')
      return true
    },
    async exercise({win,js,wait,sleep,file,queue,db}){
      const btn='.hero-actions [title=',seek='.hero-progress-track',move=(x,y)=>win.webContents.sendInputEvent({type:'mouseMove',x,y})
      const has="!!document.querySelector('.hero-progress')"
      await wait("!!document.querySelector('.hero-actions button')")
      await wait(has+"==="+taking)
      if(stage!=='hero-inactive')await wait("document.querySelector('.hero-title')?.textContent.includes('Daybreak')")
      const shot=async(n)=>{
        await sleep(450)
        const value=await js(`(()=>{const rect=e=>{const b=e.getBoundingClientRect();return [b.x,b.y,b.width,b.height]};return {track:document.querySelector('.hero-title').textContent, controls:Object.fromEntries(Array.from(document.querySelectorAll('.hero-actions button,.hero-progress-track'),e=>[e.title,rect(e)])),time:document.querySelector('.hero-time')?.innerText,clock:window.shellDiagnostics().store}})()`)
        fs.writeFileSync(file(n+'.json'),JSON.stringify(value,null,2));fs.writeFileSync(file(n+'.png'),(await win.capturePage()).toPNG());return value
      }
      const click=async(sel,f=0.5)=>{
        const {x,y}=await js(`(()=>{const r=document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect();return {x:Math.round(r.x+r.width*${f}),y:Math.round(r.y+r.height/2)}})()`)
        move(x,y);for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x,y,button:'left',clickCount:1})
      }
      await shot(stage)
      if(taking){
        await click(btn+'"下一首"]');await wait("window.shellDiagnostics().store.queue.index===1")
        await click(btn+'"上一首"]');await wait("window.shellDiagnostics().store.queue.index===0")
        await click(seek,0.317);await wait("window.shellDiagnostics().store.clock>1")
        move(1223,75);await shot(stage+'-seek')
        assert.deepEqual(trace.map(t=>t.command),['playback.next','playback.previous','playback.seek'])
        assert.equal(queue.total,12);assert.ok(Math.abs(trace[2].p.position/trace[2].duration-0.317)<.002)
      }
      fs.writeFileSync(file(stage+'-checks.json'),JSON.stringify({trace,library:db.getMetadata(),bar:host.bar},null,2))
    }
  }
  return host
}
