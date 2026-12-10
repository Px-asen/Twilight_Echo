'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.bootstrap=s=>({settings:s.DEFAULT_MINI_PLAYER_SETTINGS,motionPreference:'full',state:{...s.EMPTY_MINI_PLAYER_STATE,track:{id:'tide-eq',title:'夜间调频',artist:'Tide Radio',album:'Meridian',duration:200},isPlaying:true,currentTime:20,duration:200,queueLength:1,queueIndex:0,favoriteAvailable:!!process.env.TWILIGHT_GPUI_MINI_FAVORITE}})
exports.exercise=async({win,js,wait,sleep,file,s})=>{
  if(process.env.TWILIGHT_GPUI_MINI_META_SWAP)return require("./mini-meta.cjs")({win,js,wait,sleep,file,state:exports.bootstrap(s).state})
  if(process.env.TWILIGHT_GPUI_MINI_MARQUEE)return require("./mini-marquee.cjs")({win,js,wait,sleep,file,state:exports.bootstrap(s).state})
  if(process.env.TWILIGHT_GPUI_MINI_FAVORITE)return favorite({win,js,wait,sleep,file,s})
  const initial=exports.bootstrap(s).state, receipt={}
  await wait('document.querySelector(".mini-equalizer.active span:nth-child(3)")')
  await js('document.fonts.ready.then(()=>true)')
  await sleep(500)
  for(const [name,playing,mode,t] of [['playing-0',true,'full',0],['playing-330',true,'full',330],['playing-720',true,'full',720],['paused',false,'full',0],['reduced',true,'reduced',0],['off',true,'off',0]]){
    await js('window.compactFixture.mini('+JSON.stringify({...initial,isPlaying:playing})+','+JSON.stringify(mode)+')')
    await sleep(340)
    await js('(()=>{for(const el of document.querySelectorAll(".mini-equalizer span"))for(const a of el.getAnimations())if(a.animationName){a.pause();a.currentTime='+t+'}return true})()')
    await sleep(30)
    receipt[name]=await js('Array.from(document.querySelectorAll(".mini-equalizer span"),el=>{const s=getComputedStyle(el),b=el.getBoundingClientRect();return{y:new DOMMatrix(s.transform).d,alpha:+s.opacity,rect:[b.x,b.y,b.width,b.height],animations:el.getAnimations().map(a=>a.animationName)}})')
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
  }
  fs.writeFileSync(file('mini-equalizer.json'),JSON.stringify(receipt,null,2))
  assert.equal(receipt['playing-0'][0].y,0.25)
}
async function favorite({win,js,wait,sleep,file,s}){
 const state=exports.bootstrap(s).state, result={}
 const push=(liked,busy,mode='full')=>js('window.compactFixture.mini('+JSON.stringify({...state,favoriteAvailable:true,favoriteLiked:liked,favoriteLoading:busy})+','+JSON.stringify(mode)+')')
 const rect=()=>js('(()=>{let b=document.querySelector(".favorite-button").getBoundingClientRect();return[b.x,b.y,b.width,b.height]})()')
 const mouse=async(type)=>{let [x,y,w,h]=await rect();win.webContents.sendInputEvent({type,x:Math.round(x+w/2),y:Math.round(y+h/2),...(type==='mouseMove'?{}:{button:'left',clickCount:1})});await sleep(22)}
 const count=()=>js('window.shellDiagnostics().calls["miniPlayer.command"]||0')
 const snap=async(name)=>{
  const r=await js('(()=>{const b=document.querySelector(".favorite-button"),i=b.querySelector("i"),cs=getComputedStyle(b),ks=getComputedStyle(i),box=el=>{const b=el.getBoundingClientRect();return[b.x,b.y,b.width,b.height]},sc=s=>new DOMMatrix(s.transform).a;return{button:box(b),icon:box(i),liked:b.matches(".is-active"),busy:b.disabled,alpha:+cs.opacity,press:sc(cs),pulse:sc(ks),spring:getComputedStyle(b).getPropertyValue("--mini-spring").trim(),pop:i.getAnimations().some(a=>a.animationName==="mini-heart-pop"),calls:window.shellDiagnostics().calls["miniPlayer.command"]||0}})()')
  result[name]=r;fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());return r
 }
 const seen=()=>js('!!document.querySelector(".favorite-button.is-active")')
 await wait('document.querySelector(".favorite-button")');await js('document.fonts.ready.then(()=>true)');await sleep(350)
 if(process.env.TWILIGHT_GPUI_MINI_FAVORITE_EDGE){
  await mouse('mouseMove');await sleep(350)
  const r=await rect(),y=Math.round(r[1]+r[3]/2),before=await count()
  const hit=x=>js('!!document.elementFromPoint('+x+','+y+')?.closest(".favorite-button")')
  const at=async(x,type)=>{win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})});await sleep(30)}
  const edge=Math.round(r[0]+r[2])
  await at(edge+1,'mouseMove');await at(edge+1,'mouseDown');await at(edge+1,'mouseUp');assert.equal(await count(),before)
  await at(edge-1,'mouseMove');const hitBefore=await hit(edge-1);await at(edge-1,'mouseDown');await sleep(300);await snap('edge-held')
  const hitHeld=await hit(edge-1)
  await at(edge-1,'mouseUp');await sleep(460);await snap('edge-release')
  fs.writeFileSync(file('favorite-edge.json'),JSON.stringify({initial:r,outsideBy1:0,insideBy1:(await count())-before,hitBefore,hitHeld,states:result},null,2));return
 }
 await push(false,false);await sleep(200);await snap('ready');const before=await count()
 await mouse('mouseMove');await mouse('mouseDown');await sleep(300);assert(Math.abs((await snap('held')).press-.9)<.003);await mouse('mouseUp')
 // Hold only the browser animation clock. Each state still comes from the real button/host.
 await js('(()=>{const b=document.querySelector(".favorite-button");window.favRun=b.querySelector("i").getAnimations().find(a=>a.animationName==="mini-heart-pop");window.favClocks=[window.favRun,...b.getAnimations()];window.favClocks.forEach(a=>a.pause());return true})()')
 for(const t of [0,80,160,252,340,420]){await js('window.favClocks.forEach(a=>a.currentTime='+t+')');await sleep(25);await snap('pop-'+t);if(t===80){await push(true,false);await sleep(12);assert(await js('document.querySelector(".favorite-button i").getAnimations().includes(window.favRun)'))}}
 await js('window.favClocks.forEach(a=>a.play())')
 assert((await count())===before+1&&await seen());await mouse('mouseDown');await mouse('mouseUp');await sleep(280);assert(!(await seen()))
 await push(false,true);await sleep(270);const n=await count();await mouse('mouseDown');await sleep(280);await snap('disabled-held');await mouse('mouseUp');assert.equal(await count(),n);assert(!(await seen()))
 await push(true,false);await sleep(20);await js('(()=>{const b=document.querySelector(".favorite-button"),a=b.querySelector("i").getAnimations().find(a=>a.animationName==="mini-heart-pop");window.favClocks=[a,...b.getAnimations()];window.favClocks.forEach(c=>{c.pause();c.currentTime=80});return true})()');await sleep(30);await snap('host-liked-80');await js('window.favClocks.forEach(a=>a.play())');await sleep(435);await snap('host-liked')
 for(const mode of ['reduced','off']){await push(false,false,mode);await sleep(140);await mouse('mouseDown');await mouse('mouseUp');await sleep(45);let m=await snap(mode);assert(m.liked&&!m.pop&&Math.abs(m.pulse-1)<.001)}
 fs.writeFileSync(file('favorite.json'),JSON.stringify(result,null,2))
}
