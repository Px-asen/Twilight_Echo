'use strict'
const fs=require('node:fs')
const assert=require('node:assert/strict')
module.exports=async({win,js,wait,sleep,file,settings,settingsSnapshot})=>{
  win.setContentSize(1040,720);win.webContents.setFrameRate(60)
  await wait('document.querySelector(".onboarding-wizard .onb-backdrop")')
  await js('document.fonts.ready.then(()=>true)')
  const selectors=['.onboarding-wizard','.onb-backdrop','.onb-blob-a','.onb-blob-b','.onb-blob-c','.onb-halo','.onb-ring','.onb-grain','.onb-vignette','.onb-scene-no','.onb-btn-primary']
  const geometry=()=>js('Object.fromEntries('+JSON.stringify(selectors)+'.map(q=>{const el=document.querySelector(q);if(!el)return[q,null];const s=getComputedStyle(el),r=el.getBoundingClientRect(),m=new DOMMatrix(s.transform);return[q,{rect:[r.x,r.y,r.width,r.height],matrix:[m.a,m.b,m.c,m.d,m.e,m.f],alpha:+s.opacity,filter:s.filter,background:s.backgroundImage,color:s.backgroundColor,blend:s.mixBlendMode,anim:el.getAnimations().map(a=>({name:a.animationName,timing:a.effect.getTiming(),frames:a.effect.getKeyframes()})),bgToken:s.getPropertyValue("--onb-bg"),accent:s.getPropertyValue("--onb-accent-rgb"),pink:s.getPropertyValue("--te-glow-soft"),cyan:s.getPropertyValue("--te-glow-cyan")}]}))')
  // Reuse the exact tile shipped as a data URL by OnboardingWizard.css.
  const tile=await js(`(async()=>{const url=getComputedStyle(document.querySelector('.onb-grain')).backgroundImage.slice(5,-2);const im=new Image();im.src=url;await im.decode();const canvas=document.createElement('canvas');canvas.width=im.naturalWidth;canvas.height=im.naturalHeight;canvas.getContext('2d').drawImage(im,0,0);return canvas.toDataURL().split(',')[1]})()`)
  fs.writeFileSync(file('onboarding-grain.png'),Buffer.from(tile,'base64'))
  if(process.env.TWILIGHT_GPUI_ONBOARDING_TILE_ONLY)return
  const states={}
  for(const mode of ['full','reduced','off']){
    settings.motionPreference=mode;await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')')
    await wait('document.querySelector(".onboarding-wizard").dataset.motion==='+JSON.stringify(mode))
    await sleep(380) // let the independent wizard arrival finish before sampling the sky
    for(const t of (mode==='full'?[0,8000,18000]:[8000])){
      // Read real compositor output at the same well-defined points in slow loops.
      await js('(()=>{for(const el of document.querySelectorAll(".onb-blob,.onb-halo,.onb-ring")){for(const a of el.getAnimations()){a.pause();a.currentTime='+t+'}}return true})()');await sleep(80)
      const key='onboarding-'+mode+'-'+t;states[key]=await geometry();fs.writeFileSync(file(key+'.png'),(await win.webContents.capturePage()).toPNG())
    }
  }
  fs.writeFileSync(file('onboarding-motion.json'),JSON.stringify(states,null,2))
  assert.notDeepEqual(states['onboarding-full-0']['.onb-blob-a'].matrix,states['onboarding-full-18000']['.onb-blob-a'].matrix)
}
