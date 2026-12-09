'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{pathToFileURL}=require('node:url'),assert=require('node:assert/strict')
async function main(){
 const [ref,out,browser]=process.argv.slice(2,5).map(p=>path.resolve(p)),req=createRequire(path.join(ref,'package.json')),entry=path.join(__dirname,'fixtures/gpui-mini-art-source.mjs');fs.mkdirSync(out,{recursive:true})
 const {build}=await import(pathToFileURL(req.resolve('vite'))),{default:vue}=await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))
 const built=await build({configFile:false,logLevel:'error',root:out,publicDir:false,plugins:[vue()],resolve:{alias:{'@renderer':path.join(ref,'src/renderer/src'),'@fixture-shared':path.join(ref,'src/shared'),vue:req.resolve('vue/dist/vue.esm-bundler.js')}},define:{'process.env.NODE_ENV':'"production"','process.env':'{}',__TWILIGHT_AUTOMIX_EVALUATION__:'false'},build:{write:false,target:'esnext',assetsInlineLimit:4000000,lib:{entry,name:'MiniFixture',formats:['iife'],fileName:'mini'}}})
 const items=built[0]?.output||built.output,jackets=[0,1,2].map(i=>{const b=require('./fixtures/streaming-artwork.cjs').jacket(i);fs.writeFileSync(path.join(out,'jacket-'+i+'.png'),b);return 'data:image/png;base64,'+b.toString('base64')}); jackets.push('data:image/png;base64,bm90LWEtcG5n')
 const html=path.join(out,'mini.html');fs.writeFileSync(html,`<!DOCTYPE html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><style>${items.find(i=>i.fileName.endsWith('.css')).source}\nhtml,body,#app{width:100%;height:100%;overflow:hidden}</style><body><div id="app"></div><script>window.jackets=${JSON.stringify(jackets)}</script><script>${items.find(i=>i.type==='chunk').code.replace(/<\/script/gi,'<\\/script')}</script></body></html>`)
 const result={}
 for(const scene of ['full','reduced','off','rapid','missing','late','broken','settled']){
  await require('./fixtures/gpui-sandboxed-component-browser.cjs').run({html,out,browser,width:440,height:184},async({ask,evalPage:js,wait,win,sleep})=>{
  const push=(id,i,mode)=>js('fixture.push('+[id,i,mode].map(x=>JSON.stringify(x)).join(',')+')')
  await wait("document.querySelector('.mini-player-root.is-ready')")
  await js("document.fonts.ready.then(()=>true)");await wait("document.querySelectorAll('.mini-artwork').length===1 && document.querySelector('.mini-artwork')?.src===window.jackets[0] && !document.querySelector('.mini-art-swap-leave-active')")
 const read=()=>js(`(()=>{const resolve=s=>{let key=window.jackets.findIndex(v=>s.includes(v));return key<0?'default':String.fromCharCode(65+key)};return Object.fromEntries([['art','.mini-artwork'],['bg','.mini-background-source']].map(([k,s])=>[k,[...document.querySelectorAll(s)].map(e=>{const c=getComputedStyle(e),b=e.getBoundingClientRect();return {cover:resolve(e.src||c.backgroundImage),alpha:+c.opacity,zoom:new DOMMatrix(c.transform).a,blur:c.filter,rect:[b.x,b.y,b.width,b.height],tracks:e.getAnimations().map(a=>[a.transitionProperty,a.effect.getTiming().duration,a.effect.getKeyframes()[0]?.easing])}})]))})()`)
  const settle=async(id,i,mode)=>{await push(id,i,mode);await sleep(100);if(mode==='off')await wait("document.querySelectorAll('.mini-artwork').length===1 && document.querySelectorAll('.mini-background-source').length===1 && !document.querySelector('.mini-art-swap-enter-active,.mini-art-swap-leave-active,.mini-backdrop-fade-enter-active,.mini-backdrop-fade-leave-active')")}
  const transition=async(id,i,mode,elapsed,continuing=false)=>{
    await push(id,i,mode)
    await js(`(async()=>{for(let i=0;i<60;i++){await new Promise(requestAnimationFrame);
      const el=document.querySelector('.mini-art-swap-enter-active')
      if(!el?.getAnimations().some(a=>a.transitionProperty==='opacity'))continue
      const animations=[...document.querySelectorAll('.mini-artwork,.mini-background-source')].flatMap(el=>el.getAnimations())
      for(const a of animations){a.pause();a.currentTime=${elapsed}+(${continuing} && window.miniElapsed?.get(a) || 0)}
      window.miniElapsed=new WeakMap(animations.map(a=>[a,a.currentTime]));return true}
      throw Error('cover transition not mounted')})()`)
  }
  if(['full','reduced','rapid'].includes(scene)){
    const mode=scene==='reduced'?'reduced':'full';await settle('A',0,'off');await wait("document.querySelectorAll('.mini-artwork').length===1 && !document.querySelector('.mini-art-swap-leave-active')");await settle('A',0,mode);await transition('B',1,mode,mode==='full'?120:60)
    if(scene==='rapid')await transition('C',2,'full',95,true)
  }else if(scene==='off')await settle('B',1,'off')
  else if(scene==='broken')await settle('broken',3,'off')
  else if(scene==='settled'){
    await settle('C',2,'off'); await js('fixture.lock()'); await wait("document.querySelector('.is-position-locked')")
    const r=(await read()).art.at(-1).rect,x=r[0]+r[2]*.5,y=r[1]+r[3]*.5
    for(const [type,clickCount] of [['mousePressed',1],['mouseReleased',1],['mousePressed',2],['mouseReleased',2]])await ask('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount})
    await sleep(60);result.commands=await js('fixture.commands');assert.deepEqual(result.commands,['return'])
  }else {await settle('late',-1,'off');if(scene==='late') await transition('late',2,'full',120)}
  // Stopping page time also holds Vue's independent leave-cleanup timer.
  // Pausing just the CSS animation does not keep the old image in the DOM.
  await ask('Emulation.setVirtualTimePolicy',{policy:'pause'})
  const frame=await read()
  if(['full','reduced','late'].includes(scene))assert.equal(frame.art.length,2,scene+': outgoing cover')
  if(scene==='rapid')assert.deepEqual(frame.art.map(x=>x.cover),['A','B','C'])
  const png=await win.webContents.capturePage();assert.deepEqual((await read()).art,frame.art,scene+' moved during capture')
  result[scene]=frame;fs.writeFileSync(path.join(out,scene+'.png'),png.toPNG())
  })
 }
 fs.writeFileSync(path.join(out,'mini-art.json'),JSON.stringify(result,null,2))
}
main().catch(e=>{console.error(e);process.exitCode=1})