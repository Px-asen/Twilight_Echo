'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
const id='org.twilightecho.qa.command-cards',pages=[{id:'manual',kind:'sidebarPage',title:'曲目笔记',command:'cards.manual',icon:'pi pi-bookmark',description:'查看或重试这次曲库整理。',autoLoad:false},{id:'auto',kind:'localSidebarItem',title:'最近一次整理',command:'cards.auto',icon:'pi pi-folder-open',description:'每次打开时读取已保存的记录。',autoLoad:true}].map(x=>({...x,pluginId:id}))
exports.extensions=[{pluginId:id,ui:pages,themes:[]}];exports.settings={version:1,order:[...pages.map(p=>'plugin:'+id+':'+p.id),'local-home'],hidden:[]}
const visits={}
exports.execute=async(command,[payload])=>{const p=pages.find(p=>p.command===command);assert(p);assert.deepEqual(payload,{pageId:p.id,source:p.kind});const n=visits[p.id]=(visits[p.id]||0)+1
 if(p.id==='manual'&&n===1){await new Promise(r=>setTimeout(r,1150));throw Error('上一次整理记录暂不可读');}return {pageId:p.id,source:p.kind,visits:n,note:p.id==='auto'?'原始记录仍保存在插件中':'从上次保存继续'}}
exports.exercise=async({win,js,wait,sleep,file})=>{
 win.setContentSize(1040,720);const rect=selector=>js('(()=>{const e=document.querySelector('+JSON.stringify(selector)+');const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]})()')
 const click=async s=>{const r=await rect(s);for(const t of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type:t,x:Math.round(r[0]+r[2]/2),y:Math.round(r[1]+r[3]/2),...(t==='mouseMove'?{}:{button:'left',clickCount:1})});await sleep(40)}
 if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.title-bar .menu-btn');await sleep(380)
 const nav=key=>'[data-page-id="plugin:'+id+':'+key+'"]',snapshots={}
 const snap=async(name,sel)=>{await sleep(400);snapshots[name]={pane:await rect('.plugin-extension-page'),title:await rect('.plugin-extension-heading'),header:await rect('.plugin-extension-header'),body:await rect(sel),text:await js('document.querySelector(".plugin-extension-body").innerText')};fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())}
 await click(nav('manual'));await wait('document.querySelector(".plugin-extension-run-btn")');assert(!visits.manual);await snap('00-idle','.plugin-extension-card')
 await click('.plugin-extension-run-btn');await wait('document.querySelector(".plugin-extension-loading")');await snap('00b-loading','.plugin-extension-loading');await wait('document.querySelector(".plugin-extension-error-state")');await snap('01-error','.plugin-extension-error-state')
 await click('.plugin-extension-retry-btn');await wait('document.querySelector(".plugin-extension-text-result")');await snap('02-result','.plugin-extension-text-result')
 await click(nav('auto'));await wait('document.querySelector(".plugin-extension-text-result pre")?.innerText.includes("localSidebarItem")');await snap('03-auto','.plugin-extension-text-result')
 await click('.plugin-extension-action');await wait('JSON.parse(document.querySelector(".plugin-extension-text-result pre")?.innerText||"{}").visits===2')
 fs.writeFileSync(file('plugin-page.json'),JSON.stringify({snapshots,visits},null,2))
}
