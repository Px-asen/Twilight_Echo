'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
// Only the read-only host queries mounted alongside the real settings groups.
exports.ports = new Map([
  ['fonts.listInstalled',()=>[]],
  ['discord.getStatus',()=>({enabled:false,connected:false,lastError:null})],
  ['settings.getShortcutStatuses',()=>[]], ['settings.getCacheSize',()=>0]
])
exports.queries = new Map([['scan.watchers',()=>({enabled:false,folders:[]})],['analysis.cache.size',()=>0],['audio.recovery',()=>({kind:null,phase:'idle',error:null,engineAvailable:false,windowsServicesAvailable:false})]])
// Query the reference Core's actual registered capabilities. policy() is a local
// read; the offline transport makes any accidental network request an error.
let policyBarrier,releaseBarrier
exports.holdPolicy=()=>{policyBarrier=new Promise(resolve=>{releaseBarrier=resolve})}
exports.releasePolicy=()=>{releaseBarrier?.();policyBarrier=null;releaseBarrier=null}
exports.policy=s=>{
  const cfg=s.metadataConfiguration({NODE_ENV:'development'}),ep=()=>cfg.entityPolicy
  const offline=()=>{throw Error('unexpected metadata network request in layout reference')}
  const wiki=new s.MusicBrainzWikiProvider(ep,offline),mb=new s.MusicBrainzIdentificationProvider(ep,offline)
  const sources=s.publicMetadataSources.map(id=>new s.PublicMusicSource(id,()=>cfg.publicMusicPolicy,offline))
  const db={},updates=[new s.MusicBrainzDetailsProvider(ep,wiki),new s.PublicArtworkProvider(()=>cfg.publicArtworkPolicy,offline),...sources]
  const view=new s.CoreEntityMetadataService({database:db,policy:ep,provider:wiki,identificationProviders:()=>[mb,...sources.map(p=>p.identification())],enrichmentProviders:()=>updates}).policy()
  return policyBarrier?policyBarrier.then(()=>view):view
}
exports.exercise=async({win,js,sleep,wait,file})=>{
  win.webContents.setFrameRate(60)
  if(process.env.TWILIGHT_GPUI_METADATA_SOFT){await require('./metadata-soft-buttons.cjs').exercise({win,js,sleep,wait,file,history:exports});return}
  const center='.notice-history',body='#music-metadata-content',next='#scan-diagnostics',toggle='#music-metadata button[aria-controls]'
  const click=async(selector)=>{
    const [x,y]=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return [Math.round(r.x+Math.min(r.width/2,40)),Math.round(r.y+r.height/2)]})()`)
    for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x,y,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
  }
  const capture=async(name,start)=>{
    const frames=[];do{
      const state=await js(`(()=>{const node=e=>{if(!e||getComputedStyle(e).display==='none')return null;const b=e.getBoundingClientRect(),s=getComputedStyle(e),t=new DOMMatrix(s.transform);return {alpha:Number(s.opacity),dy:t.f,scale:t.a,y:b.top,h:b.height,inert:e.inert}};return {center:node(document.querySelector('${center}')),body:node(document.querySelector('${body}')),next:node(document.querySelector('${next}')),empty:node(document.querySelector('.notice-empty')),records:[...document.querySelectorAll('.notice-record')].map(node)}})()`)
      const img=await win.webContents.capturePage();frames.push({state,img,ms:performance.now()-start});await sleep(5)
    }while(performance.now()-start<470)
    const data=frames.map(({state,img,ms},i)=>{const f=name+'-'+String(i).padStart(2,'0')+'.png';fs.writeFileSync(file(f),img.toPNG());return {...state,ms,file:f}})
    fs.writeFileSync(file(name+'.json'),JSON.stringify(data,null,2));return data
  }

  if(process.env.TWILIGHT_GPUI_DISCLOSURE_LAYOUT){
    const geometry=async(name,selectors)=>{
      const states=await js(`(()=>{const out={};for(const sel of ${JSON.stringify(selectors)})out[sel]=[...document.querySelectorAll(sel)].map(e=>{const b=e.getBoundingClientRect(),s=getComputedStyle(e);return {text:e.innerText.slice(0,170),x:b.x,y:b.y,w:b.width,h:b.height,fg:s.color,bg:s.backgroundColor,br:s.borderTopColor,style:[s.fontSize,s.lineHeight,s.fontWeight,s.padding,s.gap,s.margin,s.borderWidth],surface:s.getPropertyValue('--notice-surface')}});return out})()`)
      fs.writeFileSync(file('layout-'+name+'.json'),JSON.stringify(states,null,2));fs.writeFileSync(file('layout-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
    }
    await js('window.noticeFixture.clear()');await click('.title-bar-tools button.settings-btn:not(.plugin-titlebar-btn):not(.zones-btn):not(.appearance-btn):not(.dsp-btn)');await wait('document.querySelector("[data-settings-category=library]")');await click('[data-settings-category=library]');await wait('document.querySelector("#music-metadata button[aria-controls]")')
    await js('document.querySelector("#music-metadata").scrollIntoView({block:"center",behavior:"instant"})');await sleep(300)
    const slots=['#music-metadata',toggle,body,body+' > *',body+' .metadata-sources-heading',body+' .setting-item',body+' .setting-copy',body+' .metadata-source',body+' .metadata-source-detail',body+' .metadata-policy',body+' details',next]
    await geometry('collapsed',slots);await click(toggle);await sleep(520);await geometry('open',slots)
    await js('document.querySelector(".metadata-source").scrollIntoView({block:"start",behavior:"instant"})');await sleep(150);await geometry('sources',slots);
    await js('window.noticeFixture.clear()');await click('.notification-btn');await sleep(550);await js('window.noticeFixture.push()');await sleep(500)
    await geometry('center',['.notice-history','.notice-history-header','.notice-history-header h2','.notice-filters','.notice-history-body','.notice-records','.notice-record','.notice-record .notice-symbol','.notice-record .notice-content','.notice-record-meta','.notice-record .notice-message','.notice-record .notice-action','.notice-history-footer'])
    return
  }
  await js('window.noticeFixture.clear()')
  let t=performance.now();await click('.notification-btn');let a=await capture('center-open',t);assert(a.at(-1).center)
  t=performance.now();await js('window.noticeFixture.push()');a=await capture('records-enter',t);assert.equal(a.at(-1).records.length,3)
  await click('.notice-record .notice-action');await wait('window.noticeFixture.runs===1');
  t=performance.now();await click('.notice-filters button:nth-child(2)');await capture('records-filter',t)
  t=performance.now();await click('.notification-btn');await capture('center-leave',t)
  await click('.title-bar-tools button.settings-btn:not(.plugin-titlebar-btn):not(.zones-btn):not(.appearance-btn):not(.dsp-btn)')
  await wait('document.querySelector("[data-settings-category=library]")');await click('[data-settings-category=library]');await wait('document.querySelector("#music-metadata button[aria-controls]")')
  await js('document.querySelector("#music-metadata").scrollIntoView({block:"center",behavior:"instant"})');await sleep(300)
  if(await js(`document.querySelector('${toggle}').getAttribute('aria-expanded')==='true'`)){await click(toggle);await sleep(240)}
  t=performance.now();await click(toggle);a=await capture('settings-enter',t);assert(a.at(-1).body)
  fs.writeFileSync(file('settings-structure.json'),JSON.stringify(await js(`[...document.querySelectorAll('#music-metadata-content [data-setting-id], #music-metadata-content section,#music-metadata-content p,#music-metadata-content .metadata-source-option,#music-metadata-content > *')].map(e=>{const b=e.getBoundingClientRect();return {cls:e.className,id:e.id,y:b.top,h:b.height,text:e.textContent.trim().slice(0,56)}})`),null,2))
  t=performance.now();await click(toggle);a=await capture('settings-leave',t);assert(!a.at(-1).body)
}
