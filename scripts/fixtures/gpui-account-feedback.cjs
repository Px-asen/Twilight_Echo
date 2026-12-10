'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.exercise=async({win,js,wait,sleep,file,componentOnly=false,offOnly=false})=>{
 if(!componentOnly){win.setPosition(-24000,-24000,false);win.setContentSize(1040,720);win.setFocusable(false);win.showInactive()} await wait('!document.hidden')
 const cases={},buttons=s=>`[...document.querySelectorAll('button')].find(e=>e.textContent.trim()===${JSON.stringify(s)})`
 const click=(expr)=>js(`(()=>{const e=${expr};if(!e||e.disabled)throw Error('button unavailable');e.click();return true})()`)
 const geometry=()=> [...document.querySelectorAll('.provider-row,.id-card,.success-burst,.success-circle,.success-tick')].map(e=>{let pseudo=e.classList.contains('success-burst')?'::before':null,s=getComputedStyle(e,pseudo),b=e.getBoundingClientRect(),m=new DOMMatrix(s.transform);return {class:e.className?.baseVal??e.className,name:e.querySelector('.provider-name')?.textContent.trim(),delay:s.animationDelay,y:m.f,scale:m.a,alpha:+s.opacity,dash:parseFloat(s.strokeDashoffset)||0,rect:[b.x,b.y,b.width,b.height]}})
 async function shot(k,t){
  await wait('!document.querySelector(".stage-enter-active,.stage-leave-active")');
  await js(`(()=>{for(const a of document.getAnimations()){const n=a.animationName||'';if(n.startsWith('shellIn')){a.finish();continue}if(['skyDrift','rowIn','drawStroke','burstRing'].some(v=>n.startsWith(v))){a.pause();a.currentTime=${t}}}return true})()`)
  await sleep(16);cases[k]=await js('('+geometry.toString()+')()');fs.writeFileSync(file(k+'.png'),(await win.webContents.capturePage()).toPNG())
 }
 if(!componentOnly){await wait('document.querySelector(".login-btn")');await click('document.querySelector(".login-btn")')} await wait('document.querySelectorAll(".provider-row").length===3')
 await shot('rows-90',90);await shot('rows-600',600);await shot('rows-edge',90)
 const target=await js("(()=>{const e=[...document.querySelectorAll('.provider-row')].find(e=>e.textContent.includes('Meridian Radio'));const b=e.getBoundingClientRect();return{x:Math.floor(b.x+b.width/2),y:Math.floor(b.bottom-1)}})()")
 for(const type of ['mouseMove','mouseDown','mouseUp'])await win.webContents.sendInputEvent({type,...target,button:'left',clickCount:1})
 await wait('document.querySelector(".id-card")');await shot('profile-90',90);await shot('profile-600',600)
 await click(buttons('全部平台'));await wait('document.querySelectorAll(".provider-row").length===3')
 await click("[...document.querySelectorAll('.provider-row')].find(e=>e.textContent.includes('Harbor Server'))")
 await wait("document.querySelectorAll('.login-page input').length===3 || [...document.querySelectorAll('button')].some(e=>e.textContent.trim()==='同意并继续')")
 if(await js("!![...document.querySelectorAll('button')].find(e=>e.textContent.trim()==='同意并继续')"))await click(buttons('同意并继续'))
 await wait("document.querySelectorAll('.login-page input').length===3")
 await js("(()=>{const a=[...document.querySelectorAll('.login-page input')];['https://music.example.test/jellyfin','listener','demo-only'].forEach((v,i)=>{a[i].value=v;a[i].dispatchEvent(new Event('input',{bubbles:true}))});return true})()")
 await click(buttons('连接服务器'));await wait('document.querySelector(".success-check")')
 if(offOnly){
  await js("document.documentElement.dataset.teMotion='off'");await shot('success-off',1000);assert.equal(cases['success-off'].find(n=>n.class==='success-circle').dash,152)
 }else{
  for(const t of [0,320,650,1000])await shot('success-'+t,t)
  assert(cases['success-320'].find(n=>n.class==='success-circle').dash>0);assert.equal(cases['success-1000'].find(n=>n.class==='success-tick').dash,0)
 }
 await wait('!document.querySelector(".success-check")')
 fs.writeFileSync(file('account-feedback.json'),JSON.stringify({completed:true,cases,edge:target},null,2))
}
