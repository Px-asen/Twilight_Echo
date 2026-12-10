'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.create=()=>{
  const trace=[]
  const host={seq:0,
    handles:n=>['playback.play','playback.pause','playback.next','playback.previous'].includes(n),
    async command(n,p,{queue,tracks,playback,win,snap}){
      if(n==='playback.play'||n==='playback.pause')playback.state=n==='playback.play'?'playing':'paused'
      else{
        queue.index=(queue.index+(n==='playback.next'?1:tracks.length-1))%tracks.length
        queue.occurrenceId='occ-'+tracks[queue.index].id
        playback.duration=playback.durationSeconds=tracks[queue.index].duration
        playback.position=playback.positionSeconds=playback.positionSec=0
        playback.state='playing'
      }
      trace.push({command:n,index:queue.index,playing:playback.state==='playing'})
      host.seq++
      await win.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(snap())+')')
      return true
    },
    async exercise({win,js,wait,sleep,file,settings,settingsSnapshot}){
      let closeRequests=0
      win.on('close',e=>{e.preventDefault();closeRequests++})
      const cases=[]
      const key=async(keyCode,modifiers=[],isAutoRepeat=false)=>{
        win.webContents.sendInputEvent({type:'keyDown',keyCode,modifiers:isAutoRepeat?[...modifiers,'isautorepeat']:modifiers})
        win.webContents.sendInputEvent({type:'keyUp',keyCode,modifiers})
        await sleep(250)
      }
      const state=()=>js('window.shellDiagnostics().store')
      const focus=selector=>js(`(()=>{document.activeElement?.blur();${selector?`document.querySelector(${JSON.stringify(selector)}).focus()`:'document.body.focus()'};return true})()`)
      const setting=async(id,enabled)=>{
        settings.shortcutEnabled={...settings.shortcutEnabled,[id]:enabled}
        await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')')
        await sleep(250)
      }
      const shot=async(name)=>{
        fs.writeFileSync(file(name+'.json'),JSON.stringify({state:await state(),trace,closeRequests,hidden:!win.isVisible()},null,2))
        fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
      }
      await wait("!!document.querySelector('.player-bar-shell [aria-label=\"下一首\"]')")
      await focus()
      await setting('playbackSpace',false)
      await key('Space');assert.equal((await state()).playing,false)
      cases.push({case:'disabled-space',playing:false})
      await setting('playbackSpace',true)
      for(const [modifiers,repeat] of [[['shift'],false],[['control'],false],[['alt'],false],[['meta'],false],[[],true]]){
        await key('Space',modifiers,repeat);assert.equal((await state()).playing,false,JSON.stringify({modifiers,repeat,trace}))
        cases.push({case:'modified-or-held-space',modifiers,repeat,playing:false})
      }
      await key('Space');await wait('window.shellDiagnostics().store.playing===true')
      await shot('space-playing')
      await key('Space',[],true);assert.equal((await state()).playing,true)
      await key('Space');await wait('window.shellDiagnostics().store.playing===false')
      cases.push({case:'space-toggle-once',playing:false})
      await focus('.player-bar-shell [aria-label="下一首"]')
      await key('Space');await wait('window.shellDiagnostics().store.queue.index===1')
      await key('Space');await wait('window.shellDiagnostics().store.queue.index===2')
      assert.equal(trace.filter(t=>t.command==='playback.next').length,2)
      await shot('next-focused')
      cases.push({case:'focused-next',index:2})
      await focus();await key('Space');await wait('window.shellDiagnostics().store.playing===false')
      await focus('.player-bar-shell [aria-label="播放列表"]')
      const count=trace.length
      await key('Space');assert.equal(trace.length,count)
      await shot('queue-keyboard')
      cases.push({case:'queue-space-isolated',playing:false})
      await setting('closeWindow',false);await key('W',['control']);assert.equal(closeRequests,0)
      await setting('closeWindow',true)
      await key('W',['control'],true);assert.equal(closeRequests,0)
      await key('W',['control','shift']);assert.equal(closeRequests,0)
      await key('W',['control']);assert.equal(closeRequests,1)
      cases.push({case:'close-window',enabledRequests:1,disabledRequests:0})
      fs.writeFileSync(file('keyboard-actions.json'),JSON.stringify({cases,trace,closeRequests,hidden:!win.isVisible(),input:'Electron key-down plus key-up; original renderer and window shortcut'},null,2))
    }
  }
  return host
}
