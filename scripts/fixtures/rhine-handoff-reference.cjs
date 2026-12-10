'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
module.exports=async function(openCase,sleep,out,mode){
 const c=await openCase('handoff')
 const layers=()=>c.js(`Object.fromEntries(['.music-vignette','.music-browse-veil','#music-browse','#music-overview'].map(s=>{const e=document.querySelector(s),v=getComputedStyle(e),r=e.getBoundingClientRect();return [s,{visible:e.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}),bg:v.backgroundImage,opacity:v.opacity,rect:[r.x,r.y,r.width,r.height]}]}))`)
 const state=()=>c.js(`(()=>{const s=rhineMusic.stats();return {id:s.selectedAlbumId,cell:s.selectedCell,returning:s.returningFiles,returningAppearance:s.returningAppearance,placement:s.musicPlacement,phase:rhineMusic.presentation.phase,camera:s.cameraDistance,t:performance.now()}})()`)
 const shot=async label=>{await c.js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');return c.shot(label)}
 await c.key('.rhine-loading','Enter');await c.ready()
 if(mode==='overview-night'){
   await c.click('.theme-switch button[data-theme="night"]');await sleep(1000)
   await c.click('[data-action="overview"]');await sleep(2400)
   const snapshot=await shot('overview-night');assert.equal(snapshot.stats.theme,'night')
   await c.finish();return
 }
 await c.click('[data-action="overview"]');await sleep(2400)
 const overviewLayers=await layers();await shot('overview-day')
 await c.js(`document.querySelector('.music-vignette').style.visibility='hidden';document.querySelector('.music-browse-veil').style.visibility='hidden'`)
 await sleep(300);await shot('overview-diagnostic-no-overlays')
 await c.js(`document.querySelector('.music-vignette').style.removeProperty('visibility');document.querySelector('.music-browse-veil').style.removeProperty('visibility')`)
 await c.click('.overview-return');await c.until('rhineMusic.presentation.archiveReady')
 await c.click('[data-action="open"]');await c.until('rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"')
 const first=await state(),samples=[]
 const click=action=>c.click('#music-detail [data-action="'+action+'"]')
 await click('next');await c.until('rhineMusic.stats().returningFiles>0');samples.push(await state());await shot('outgoing')
 await click('prev');samples.push(await state())
 await c.until('rhineMusic.presentation.phase==="detail" && rhineMusic.stats().returningFiles===0 && document.querySelector("#music-detail").dataset.transition==="open"')
 const returned=await state();assert.equal(returned.id,first.id)
 // Same two commands as the native probe, within one 240 ms text exit.
 const doubleTarget=await c.js(`(()=>{const a=rhineMusic.library.albums.find(a=>a.id===rhineMusic.stats().selectedAlbumId);const column=rhineMusic.library.albums.filter(x=>x.genreId===a.genreId);return column[(column.findIndex(x=>x.id===a.id)+2)%column.length].id})()`)
 await c.js(`(()=>{window.handoffVisits=[];window.handoffWatch=true;const tick=()=>{const id=rhineMusic.stats().selectedAlbumId;if(window.handoffVisits.at(-1)!==id)window.handoffVisits.push(id);if(window.handoffWatch) requestAnimationFrame(tick)};tick();for(const k of [1,2])document.querySelector('#music-detail').dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true,cancelable:true}))})()`)
 await c.until(`rhineMusic.stats().selectedAlbumId===${JSON.stringify(doubleTarget)} && rhineMusic.stats().returningFiles>0`)
 await shot('latest-target')
 const visits=await c.js('window.handoffWatch=false;window.handoffVisits')
 assert.ok(visits.every(id=>id===first.id||id===doubleTarget),JSON.stringify(visits))
 await c.key('#music-detail','Escape')
 await c.until('rhineMusic.presentation.phase==="archive" && rhineMusic.presentation.archiveReady && rhineMusic.stats().returningFiles===0')
 await shot('cancelled-shelf')
 const receipt={first,returned,samples,doubleTarget,visits,cancelled:await state(),overviewLayers}
 fs.writeFileSync(path.join(out,'handoff-receipt.json'),JSON.stringify(receipt,null,2));await c.finish()
}
