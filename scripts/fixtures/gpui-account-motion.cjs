'use strict'
const fs=require('node:fs'), path=require('node:path'), {pathToFileURL}=require('node:url')
const list=[]
const ready=import(pathToFileURL(path.join(__dirname,'account-provider.mjs')).href).then(m=>m.activate({twilight:{providers:{register:p=>list.push(p)}}}))
exports.core=async(n,p)=>{
  await ready
  if(n==='providers.list')return list.map(({id,name,ui,capabilities,...methods})=>({id,name,ui,capabilities,supportedMethods:Object.keys(methods)}))
  const entry=list.find(e=>e.id===p.providerId)
  if(!entry||typeof entry[p.method]!=='function')throw Error('Unexpected provider call '+JSON.stringify(p))
  return entry[p.method](...(p.args||[]))
}
exports.exercise=async({win,js,wait,sleep,file})=>{
  if(process.env.TWILIGHT_GPUI_ACCOUNT_FEEDBACK==='1')return require('./account-feedback.cjs').exercise({win,js,wait,sleep,file})
  win.setPosition(-24000,-24000,false);win.setContentSize(1040,720);win.showInactive()
  await wait("!document.hidden")
  fs.writeFileSync(file('account-viewport.json'),JSON.stringify(await js('[innerWidth,innerHeight,devicePixelRatio]')))
  await wait('document.querySelector(".login-btn")')
  await js('document.querySelector(".login-btn").click()')
  await wait('document.querySelector(".login-page")')
  const clickIf=async(q)=>js('(()=>{const e=document.querySelector('+JSON.stringify(q)+');if(e)e.click();return !!e})()')
  const states={}
  await wait('document.querySelector(".provider-row, .login-disclaimer, .qr-scanline, [role=alertdialog], .disclaimer-dialog")')
  await clickIf('.provider-row')
  await wait('document.querySelector(".qr-scanline") || [...document.querySelectorAll(".login-page button, [role=dialog] button")].some(b=>b.textContent.trim()==="同意并继续")')
  await js('([...document.querySelectorAll("button")].find(b=>b.textContent.trim()==="同意并继续")?.click(),true)')
  await wait('document.querySelector(".qr-scanline")')
  await sleep(650)
  const sample=async(label,t)=>{
    const selectors=['.sky-blob-a','.sky-blob-b','.qr-scanline','.qr-dot']
    await js('(()=>{for(const leaf of document.querySelectorAll(".login-page .sky-blob,.qr-scanline,.qr-dot")){for(const e of leaf.getAnimations()){e.pause();e.currentTime='+t+'}}return true})()')
    await sleep(35)
    const r=await js('Object.fromEntries('+JSON.stringify(selectors)+'.map(q=>{const e=document.querySelector(q);if(!e)return[q,null];const s=getComputedStyle(e),m=new DOMMatrix(s.transform),b=e.getBoundingClientRect();return[q,{rect:[b.x,b.y,b.width,b.height],matrix:[m.a,m.b,m.c,m.d,m.e,m.f],alpha:+s.opacity}]}))')
    states[label]=r;fs.writeFileSync(file(label+'.png'),(await win.webContents.capturePage()).toPNG())
  }
  for(const t of [0,600,1200,2200])await sample('ready-'+t,t)
  await wait('document.querySelector(".qr-dot.scanned")')
  await sample('scanned-500',500)
  fs.writeFileSync(file('account-motion.json'),JSON.stringify(states,null,2))
}
