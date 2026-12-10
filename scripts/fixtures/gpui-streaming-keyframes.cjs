'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
module.exports=async({win,js,ui,point,wait,sleep,file,host})=>{
 const ink=()=>{const box=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]},scope=document.querySelector('.tls-stage')||document.querySelector('.hero-stage')
  return {viewport:[innerWidth,innerHeight],policy:document.documentElement.dataset.teMotion,stage:scope&&box(scope),
   nodes:[...scope.querySelectorAll('.hero-collage-card,.tls-disc,.tls-orbit,.tls-eq i,.tls-progress-beam,.tls-dots i,.tls-title')].map(e=>{
    const s=getComputedStyle(e);return {class:e.className,parent:e.parentElement.className,rect:box(e),ink:s.transform,alpha:s.opacity,animation:s.animationName,time:e.getAnimations()[0]?.currentTime}
   })}
 }
 const cases={}
 const capture=async key=>{cases[key]=await js('('+ink.toString()+')()');fs.writeFileSync(file(key+'.png'),(await win.webContents.capturePage()).toPNG())}
 const policy=async p=>{await js('window.shellWire("settings.update",{motionPreference:'+JSON.stringify(p)+'}).then(window.compactFixture.settings)');await sleep(260)}
 await policy('full');await wait('document.querySelector(".hero-collage-card-0 img")')
 const mouse=await point('.hero-stage');win.webContents.sendInputEvent({type:'mouseMove',...mouse});await sleep(50)
 await capture('collage-a');await sleep(3100); await capture('collage-b')
 assert.equal(cases['collage-a'].nodes.length,3);assert(cases['collage-b'].nodes.some((n,i)=>n.ink!==cases['collage-a'].nodes[i].ink))
 for(const p of ['reduced','off']){await policy(p);await capture('collage-'+p)}
 await policy('full');host.setMode('library-loading');await ui('.menu-btn')
 await js('document.querySelector(".menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]")?.click()')
 await wait('document.querySelector("[data-page-id=library]")');await ui('[data-page-id=library]')
 if(await js('document.querySelector(".menu-btn")?.getAttribute("aria-expanded")==="true"'))await ui('.menu-btn')
 await wait('document.querySelector(".tls-stage")'); await capture('loading-a');await sleep(1250);await capture('loading-b')
 await policy('off');await capture('loading-off');assert.equal(host.commits.length,0)
 fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,cases},null,2));host.release()
}
