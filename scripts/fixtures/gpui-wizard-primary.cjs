'use strict'
const fs=require('node:fs')
module.exports=async({win,js,wait,sleep,file})=>{
  const out={}
  await wait('document.querySelector(".onb-btn-primary")')
  const state=()=>js('(()=>{const el=document.querySelector(".onb-btn-primary"),b=el.getBoundingClientRect(),s=getComputedStyle(el),a=getComputedStyle(el,"::before"),ic=getComputedStyle(el.querySelector("i"));return {b:[b.x,b.y,b.width,b.height],pose:s.transform,shadow:s.boxShadow,alpha:s.opacity,filter:s.filter,sheen:a.transform,arrow:ic.transform,animations:el.getAnimations().map(a=>[a.animationName,a.playState,a.currentTime])}})()')
  const pic=async(k)=>{out[k]=await state();fs.writeFileSync(file('wizard-primary-'+k+'.png'),(await win.webContents.capturePage()).toPNG())}
  const event=(type,p)=>win.webContents.sendInputEvent({type,...p,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  win.setContentSize(1040,720);await sleep(1200)
  const b=(await state()).b,p={x:Math.floor(b[0]+b[2]/2),y:Math.floor(b[1]+b[3]/2)},outside={x:32,y:160}
  if(process.env.TWILIGHT_GPUI_WIZARD_SHEEN) {
    const t=Number(process.env.TWILIGHT_GPUI_WIZARD_SHEEN)
    if(!(t>0 && t<1))throw Error('expected intermediate native sheen position')
    event('mouseMove',p)
    await wait('document.querySelector(".onb-btn-primary").getAnimations({subtree:true}).some(a=>a.transitionProperty==="transform" && a.effect.getKeyframes().some(f=>String(f.transform).includes("%")))')
    const data=await js(`(()=>{const el=document.querySelector('.onb-btn-primary'), width=el.offsetWidth,anim=el.getAnimations({subtree:true}).find(a=>a.transitionProperty==="transform"&&a.effect.getKeyframes().some(f=>String(f.transform).includes("%")));
      anim.pause();let lo=0,hi=anim.effect.getTiming().duration;const phase=()=>((new DOMMatrix(getComputedStyle(el,"::before").transform).e/width)+1.3)/2.6;
      for(let i=0;i<16;i++){const m=(lo+hi)/2;anim.currentTime=m;if(phase()<${t})lo=m;else hi=m}return {fraction:phase(),sampleTime:anim.currentTime}})()`)
    await sleep(35);fs.writeFileSync(file('wizard-primary-sweep-matched.png'),(await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file('wizard-primary-sweep-matched.json'),JSON.stringify(data));return
  }
  await pic('rest')
  event('mouseMove',p);await sleep(34);await pic('sweep');await sleep(650);await pic('hover')
  event('mouseDown',p);await sleep(130);await pic('pressed');event('mouseMove',outside);event('mouseUp',outside);await sleep(700);await pic('cancel')
  event('mouseMove',p);event('mouseDown',p);event('mouseUp',p)
  await wait('document.querySelector(".onb-btn-primary").disabled');await sleep(400);await pic('disabled')
  fs.writeFileSync(file('wizard-primary.json'),JSON.stringify(out,null,2))
}
