'use strict'
const fs=require('node:fs')
const assert=require('node:assert/strict')

exports.exercise=async ({win,js,wait,sleep,file})=>{
  const click=async (selector)=>{
    const p=await js("(()=>{const e=document.querySelector("+JSON.stringify(selector)+");if(!e)return null;const r=e.getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()")
    assert(p,'missing '+selector)
    for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x:p[0],y:p[1],...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  const save=(key,v)=>fs.writeFileSync(file(key),JSON.stringify(v,null,2))
  win.setContentSize(1040,720);win.webContents.setFrameRate(60)
  await wait('document.querySelector(".side-menu")')
  if(!await js('document.querySelector(".side-menu").classList.contains("open")'))await click('.title-bar .menu-btn')
  if(process.env.TWILIGHT_GPUI_NAME_ENTRY_ONLY){await sleep(450);return require('./name-entry-motion.cjs')({win,js,wait,sleep,file,click})}
  await sleep(450);await click('[data-page-id="search"]');await wait('document.querySelector(".streaming-search-box")')
  const selectors=['.streaming-page','.streaming-content','.streaming-content-header','.streaming-header-right','.streaming-search-box','.streaming-search-tabs','.search-type-group','.search-source-trigger','.streaming-content-body']
  const pick=process.env.TWILIGHT_GPUI_WORKSPACE_CASES?.split(',')
  const wanted=n=>!pick || pick.includes(n)
  const geom={}
  if(wanted('geometry'))for(const width of [760,1040,1280,1600]){
    win.setContentSize(width,720);await sleep(360)
    geom[width]=await js("Object.fromEntries("+JSON.stringify(selectors)+".map(q=>{const e=document.querySelector(q);if(!e)return[q,null];const r=e.getBoundingClientRect(),s=getComputedStyle(e);return [q,{rect:[r.x,r.y,r.width,r.height],padding:[s.paddingLeft,s.paddingTop,s.paddingRight,s.paddingBottom],margin:[s.marginLeft,s.marginRight],flex:s.flex,display:s.display}]}))")
    fs.writeFileSync(file('workspace-search-'+width+'.png'),(await win.webContents.capturePage()).toPNG())
  }
  if(wanted('geometry'))save('workspace-search.json',geom)
  win.setContentSize(1040,720);await sleep(360)
  const source=[]
  for(const [name,selector] of [['settings','.title-bar .settings-btn:not(.dsp-btn,.zones-btn,.appearance-btn,.plugin-titlebar-btn)'],['settings-close','.title-bar .back-btn'],['appearance','.title-bar .appearance-btn'],['appearance-close','.title-bar .back-btn'],['plugins','.title-bar .plugins-btn'],['plugins-close','.title-bar .back-btn'],['login','.title-bar .login-btn'],['login-close','.title-bar .back-btn']]){
    if(!wanted(name.replace(/-close$/,'')))continue
    await js(`(()=>{window.workspaceTrace=[];let t=performance.now();function tick(){window.workspaceTrace.push({ms:performance.now()-t,s:[...document.querySelectorAll('[data-motion-phase]')].map(e=>{let s=getComputedStyle(e),m=new DOMMatrix(s.transform),r=e.getBoundingClientRect();return{name:e.dataset.motionSurface,phase:e.dataset.motionPhase,opacity:+s.opacity,y:m.m42,x:m.m41,inert:e.inert,duration:e.getAnimations()[0]?.effect.getTiming().duration,rect:[r.x,r.y,r.width,r.height]}})});if(performance.now()-t<700)requestAnimationFrame(tick)}requestAnimationFrame(tick);return true})()`)
    await click(selector)
    const shots=[];const t=performance.now()
    do{const img=await win.webContents.capturePage(),f='workspace-'+name+'-'+String(shots.length).padStart(2,'0')+'.png';shots.push({ms:performance.now()-t,file:f});fs.writeFileSync(file(f),img.toPNG());await sleep(6)}while(performance.now()-t<750)
    if(name==='appearance'){
      await wait('document.querySelector(".appearance-window-preview iframe") && !document.querySelector(".appearance-preview-placeholder") && !document.querySelector(".studio-message.error")')
      fs.writeFileSync(file('workspace-appearance-ready.png'),(await win.webContents.capturePage()).toPNG())
    }
    const result={name,shots,frames:await js('window.workspaceTrace')}
    save('workspace-'+name+'.json',result);source.push({name,surfaces:[...new Set(result.frames.flatMap(f=>f.s.map(s=>s.name+':'+s.phase)))]});save(pick?'workspace-selected-cases.json':'workspace-cases.json',source)
  }
}
